//! The player's account on the Network, with which they play on every server that takes it, and the
//! making of accounts: there, and on a server that has its own. What is typed for a server goes to
//! that server alone. A server gets a pass from the Network, never the sign-in itself.

use std::time::Duration;

use iced::widget::{
    Column, center, checkbox, column, container, mouse_area, opaque, operation, row, scrollable,
    text_input,
};
use iced::{Alignment, Color, Length, Task};
use serde_json::{Value, json};
use ureq::Agent;
use zeroize::{Zeroize, Zeroizing};

use crate::app::{self, Launcher, work};
use crate::keys::{self, reach};
use crate::look::{self, strong, words};
use crate::play::{self, Refused, SignedIn};
use crate::server::ServerInfo;
use crate::servers::NETWORK;
use crate::view::{Part, link, plain};
use crate::{kept, texts};

const ANSWER_MAX: u64 = 64 * 1024;
const SLOWEST: Duration = Duration::from_secs(30);

/// What is kept in place of a sign-in for an account that is reached with the Network's.
pub const MARK: &str = "network";

/// What a pass begins with where a server asks for the account's password.
const PASS: &str = "network-pass:";

fn site() -> Option<&'static str> {
    let tested = cfg!(test).then_some("https://network.invalid");
    NETWORK.or(tested).map(|at| at.trim_end_matches('/')).filter(|at| !at.is_empty())
}

/// Whether players sign in to the server with an account of this launcher's own Network.
pub fn is_taken(info: &ServerInfo) -> bool {
    let named = info.network.as_deref().map(|at| at.trim_end_matches('/'));
    named.is_some() && named == site()
}

/// What the window about the Network account begins with.
pub fn first(app: &Launcher) -> Step {
    if app.settings.network.is_some() { Step::Account } else { Step::SignIn }
}

fn token() -> Option<Zeroizing<String>> {
    kept::load(site()?, MARK)
}

pub fn is_marked(server: &str, name: &str) -> bool {
    kept::load(server, name).is_some_and(|token| token.as_str() == MARK)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// The Network account's username; where one signs in, the address does as well.
    User,
    Email,
    Password,
    Code,
    /// The login name on a server.
    Login,
    /// The In-Game Name.
    Name,
    Invite,
}

const FIELDS: usize = 7;

impl Field {
    fn id(self) -> &'static str {
        match self {
            Self::User => "join-user",
            Self::Email => "join-email",
            Self::Password => "join-password",
            Self::Code => "join-code",
            Self::Login => "join-login",
            Self::Name => "join-name",
            Self::Invite => "join-invite",
        }
    }
}

/// What the window over the others asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    SignIn,
    /// The code of an authenticator app.
    Second,
    Join,
    JoinCode,
    Forgot,
    ForgotCode,
    /// The Network account that is signed in.
    Account,
    /// An account of the open server's own.
    Server,
    ServerCode,
    /// An admin has to let the new account in.
    Waits,
    /// A Network player is new on the open server.
    Choose,
    /// The account that they have there already.
    Own,
}

/// An answer that goes on with the next step.
#[derive(Clone)]
pub enum Reply {
    Wait(Step, String),
    SignedIn(Zeroizing<String>, String),
    Changed,
    /// The account on the server is made; true when an admin has to let it in first.
    Made(bool),
    /// In to the server.
    In(Box<SignedIn>),
}

#[derive(Clone)]
pub struct Trouble {
    why: String,
    field: Option<Field>,
    /// The sign-in is over, or the step has to begin again.
    over: bool,
    /// The account on the server asks for a code.
    code: bool,
}

impl Trouble {
    fn plain(why: impl Into<String>) -> Self {
        Self { why: why.into(), field: None, over: false, code: false }
    }

    fn silent() -> Self {
        Self::plain(t!("network.no_answer"))
    }
}

#[derive(Clone)]
pub enum Message {
    Open(Step),
    Close,
    Typed(Field, String),
    Show(bool),
    Send,
    /// Joins the open server with the account of this name there.
    Use(String),
    /// The answer to the question with this number.
    Answered(u64, Result<Reply, Trouble>),
    /// Plays on the open server with the Network account.
    Enter,
    Entered(String, Result<Box<SignedIn>, Entry>),
    SignOut,
    Site,
}

/// Why a Network player is not in.
#[derive(Clone)]
pub enum Entry {
    /// They have no account on the server yet: with what they get one, and whether they may have a
    /// new one, for an invite or without.
    New {
        claim: String,
        new: Option<bool>,
    },
    Refused(Refused),
    /// The Network ended the sign-in to it.
    SignedOut(Trouble),
}

fn send(message: Message) -> app::Message {
    app::Message::Network(message)
}

#[derive(Default)]
pub struct Page {
    pub step: Option<Step>,
    typed: [String; FIELDS],
    /// What the code typed next belongs to.
    wait: String,
    claim: String,
    /// Whether the server gives new accounts, and whether for an invite alone.
    new: Option<bool>,
    asks_code: bool,
    shown: bool,
    working: bool,
    asked: u64,
    trouble: Option<Trouble>,
    said: Option<&'static str>,
}

impl Drop for Page {
    fn drop(&mut self) {
        self.typed.iter_mut().for_each(Zeroize::zeroize);
    }
}

/// What the Network says no with, by its word for it.
fn told(why: &str, said: &str) -> String {
    match why {
        "no-match" => t!("network.no_match").into(),
        "wrong-code" => t!("network.wrong_code").into(),
        "start-again" => t!("network.start_again").into(),
        "too-many" => t!("network.too_many").into(),
        "password-length" => t!("network.password_rule").into(),
        "password-common" => t!("network.easy_to_guess").into(),
        "not-an-address" => t!("network.not_an_address").into(),
        "username-taken" => t!("network.username_taken").into(),
        "username-rule" => t!("network.username_rule").into(),
        "signed-out" => t!("network.signed_out").into(),
        "not-taken" => t!("network.not_taken").into(),
        _ if said.is_empty() => t!("network.no_answer").into(),
        _ => look::short(said, 300),
    }
}

/// Posts `body` to the Network.
fn post(agent: &Agent, path: &str, token: Option<&str>, body: &Value) -> Result<Value, Trouble> {
    let site = site().ok_or_else(Trouble::silent)?;
    let mut request = agent
        .post(format!("{site}{path}"))
        .config()
        .timeout_global(Some(SLOWEST))
        .build()
        .header("Content-Type", "application/json");
    if let Some(token) = token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    let body = Zeroizing::new(body.to_string());
    let mut answer = request.send(body.as_str()).map_err(|_| Trouble::silent())?;
    let good = answer.status().is_success();
    let text = answer.body_mut().with_config().limit(ANSWER_MAX).read_to_string();
    let text = Zeroizing::new(text.unwrap_or_default());
    let said: Value = serde_json::from_str(&text).map_err(|_| Trouble::silent())?;
    if good {
        return Ok(said);
    }
    let why = said["why"].as_str().unwrap_or_default();
    let field = match why {
        "no-match" | "password-length" | "password-common" => Some(Field::Password),
        "wrong-code" => Some(Field::Code),
        "not-an-address" => Some(Field::Email),
        "username-taken" | "username-rule" => Some(Field::User),
        _ => None,
    };
    let over = matches!(why, "signed-out" | "start-again");
    let why = told(why, said["error"].as_str().unwrap_or_default());
    Err(Trouble { why, field, over, code: false })
}

/// The word `name` of an answer.
fn word(said: &Value, name: &str) -> Result<String, Trouble> {
    said[name].as_str().map(str::to_owned).ok_or_else(Trouble::silent)
}

fn signed(said: &Value) -> Result<Reply, Trouble> {
    Ok(Reply::SignedIn(Zeroizing::new(word(said, "token")?), word(said, "username")?))
}

/// A pass for the server that is open, by the address that the launcher speaks to.
fn pass(agent: &Agent, info: &ServerInfo) -> Result<Zeroizing<String>, Trouble> {
    if !is_taken(info) {
        return Err(Trouble::plain(t!("network.not_taken")));
    }
    let ended = || Trouble { over: true, ..Trouble::plain(t!("network.signed_out")) };
    let token = token().ok_or_else(ended)?;
    let body = json!({ "address": info.login.trim_end_matches('/') });
    let said = post(agent, "/v1/passes", Some(&token), &body)?;
    word(&said, "pass").map(Zeroizing::new)
}

/// What stands for the password on the account page of an account that has none to type.
pub fn proof(
    agent: &Agent,
    info: &ServerInfo,
) -> Result<(Zeroizing<String>, Zeroizing<String>), String> {
    let pass = pass(agent, info).map_err(|trouble| trouble.why)?;
    let password = Zeroizing::new(format!("{PASS}{}", *pass));
    Ok((pass, password))
}

/// Signs in to the server with the Network account.
pub fn enter(agent: &Agent, info: &ServerInfo) -> Result<SignedIn, Entry> {
    let pass = pass(agent, info).map_err(|trouble| match trouble.over {
        true => Entry::SignedOut(trouble),
        false => Entry::Refused(Refused::Failed(trouble.why)),
    })?;
    let form = [("pass", pass.as_str())];
    match play::ask_network(agent, info, "network", &form) {
        Ok(play::Entered::In(signed)) => Ok(marked(signed)),
        Ok(play::Entered::New { claim, new }) => {
            let new = new.map(|new| new == "invite");
            Err(Entry::New { claim, new })
        }
        Err(refused) => Err(Entry::Refused(refused)),
    }
}

fn marked(signed: SignedIn) -> SignedIn {
    SignedIn { token: Some(Zeroizing::new(MARK.to_owned())), ..signed }
}

fn refused(refused: Refused) -> Trouble {
    match refused {
        Refused::Code { wrong, why, .. } => {
            Trouble { why, field: wrong.then_some(Field::Code), over: false, code: true }
        }
        Refused::Told(why) | Refused::Ended(why) | Refused::Failed(why) => Trouble::plain(why),
    }
}

/// Takes the account that `form` shows on the server for the player of the claim.
fn connect(agent: &Agent, info: &ServerInfo, form: &[(&str, &str)]) -> Result<Reply, Trouble> {
    match play::ask_network(agent, info, "network/connect", form) {
        Ok(play::Entered::In(signed)) => Ok(Reply::In(Box::new(marked(signed)))),
        Ok(play::Entered::New { .. }) => Err(Trouble::silent()),
        Err(error) => Err(refused(error)),
    }
}

/// Asks the server for an account of its own, and proves the address with the code that one mails.
fn join(
    agent: &Agent,
    info: &ServerInfo,
    what: &str,
    form: &[(&str, &str)],
) -> Result<Value, Trouble> {
    let url = format!("{}/launcher/{what}", info.login.trim_end_matches('/'));
    let sent = agent.post(url).header("Accept-Language", tag()).send_form(form.iter().copied());
    let mut answer = sent.map_err(|error| Trouble::plain(crate::server::unreachable(&error)))?;
    let good = answer.status().is_success();
    let text = answer.body_mut().with_config().limit(ANSWER_MAX).read_to_string();
    let said: Value = serde_json::from_str(&text.unwrap_or_default())
        .map_err(|_| Trouble::plain(t!("play.the_servers_answer_cannot_be_used")))?;
    if good {
        return Ok(said);
    }
    let field = match said["field"].as_str() {
        Some("login") => Some(Field::Login),
        Some("password" | "password2") => Some(Field::Password),
        Some("email") => Some(Field::Email),
        Some("name") => Some(Field::Name),
        Some("code") if what == "join/code" => Some(Field::Code),
        Some("code") => Some(Field::Invite),
        _ => None,
    };
    let over = what == "join/code" && field != Some(Field::Code);
    let error = said["error"].as_str().unwrap_or_default();
    let why = match said["why"].as_str() {
        Some(why) => told(why, error),
        None => look::short(error, 300),
    };
    Err(Trouble { why, field, over, code: false })
}

/// The language that a server answers in.
pub fn tag() -> &'static str {
    texts::language().tag()
}

/// What the server's own form takes besides a login name and a password.
#[derive(Clone, Copy, Default)]
struct Asks {
    invite: bool,
    /// An In-Game Name, and an address to which it mails a code.
    mail: bool,
}

impl Asks {
    fn of(info: Option<&ServerInfo>) -> Self {
        let invite = info.is_some_and(ServerInfo::wants_invite);
        Self { invite, mail: info.is_none_or(|info| info.join.is_some()) }
    }
}

impl Page {
    fn text(&self, field: Field) -> &str {
        &self.typed[field as usize]
    }

    fn fields(&self, asks: Asks) -> Vec<Field> {
        match self.step {
            Some(Step::SignIn) => vec![Field::User, Field::Password],
            Some(Step::Join) => vec![Field::User, Field::Email, Field::Password],
            Some(Step::Second | Step::JoinCode | Step::ServerCode) => vec![Field::Code],
            Some(Step::Forgot) => vec![Field::User],
            Some(Step::ForgotCode) => vec![Field::Code, Field::Password],
            Some(Step::Server) => {
                let mut all = match asks.mail {
                    true => vec![Field::Login, Field::Name, Field::Email, Field::Password],
                    false => vec![Field::Login, Field::Password],
                };
                all.extend(asks.invite.then_some(Field::Invite));
                all
            }
            Some(Step::Choose) if self.new == Some(true) => vec![Field::Invite],
            Some(Step::Own) if self.asks_code => vec![Field::Code],
            Some(Step::Own) => vec![Field::Login, Field::Password],
            Some(Step::Account | Step::Choose | Step::Waits) | None => Vec::new(),
        }
    }

    fn is_full(&self, asks: Asks) -> bool {
        self.fields(asks).iter().all(|field| !self.text(*field).trim().is_empty())
    }

    fn close(&mut self) {
        let asked = self.asked + 1;
        *self = Self::default();
        self.asked = asked;
    }

    fn go(&mut self, step: Step) -> Task<app::Message> {
        self.typed[Field::Code as usize].zeroize();
        let keeps = matches!(step, Step::Second | Step::JoinCode | Step::ServerCode | Step::Own);
        if !keeps {
            self.typed[Field::Password as usize].zeroize();
        }
        // An address typed to sign in with is no username.
        if step == Step::Join && self.text(Field::User).contains('@') {
            self.typed[Field::Email as usize] =
                std::mem::take(&mut self.typed[Field::User as usize]);
        }
        (self.step, self.working, self.shown) = (Some(step), false, false);
        (self.trouble, self.said, self.asks_code) = (None, None, false);
        self.asked += 1;
        let first = self.fields(Asks::default()).first().copied();
        first.map_or_else(keys::let_go, |field| operation::focus(field.id()))
    }

    /// Runs `job` and brings its answer back.
    fn ask(
        &mut self,
        job: impl FnOnce() -> Result<Reply, Trouble> + Send + 'static,
    ) -> Task<app::Message> {
        self.asked += 1;
        (self.working, self.trouble, self.said) = (true, None, None);
        let number = self.asked;
        work(move || send(Message::Answered(number, job())))
    }

    fn submit(&mut self, agent: &Agent, info: Option<&ServerInfo>) -> Task<app::Message> {
        let asks = Asks::of(info);
        let Some(step) = self.step.filter(|_| !self.working && self.is_full(asks)) else {
            return Task::none();
        };
        let agent = agent.clone();
        let typed = |field| Zeroizing::new(self.text(field).trim().to_owned());
        let password = Zeroizing::new(self.text(Field::Password).to_owned());
        let [name, email, code] = [Field::User, Field::Email, Field::Code].map(typed);
        let wait = self.wait.clone();
        match step {
            Step::SignIn => self.ask(move || {
                let body = json!({ "name": *name, "password": *password, "launcher": true });
                let said = post(&agent, "/v1/account/signin", None, &body)?;
                match said["step"].as_str() {
                    Some(wait) => Ok(Reply::Wait(Step::Second, wait.to_owned())),
                    None => signed(&said),
                }
            }),
            Step::Join => self.ask(move || {
                let body = json!({ "username": *name, "email": *email, "password": *password });
                let said = post(&agent, "/v1/account/join", None, &body)?;
                Ok(Reply::Wait(Step::JoinCode, word(&said, "wait")?))
            }),
            Step::Forgot => self.ask(move || {
                let said = post(&agent, "/v1/account/forgot", None, &json!({ "name": *name }))?;
                Ok(Reply::Wait(Step::ForgotCode, word(&said, "wait")?))
            }),
            Step::Second | Step::JoinCode => self.ask(move || {
                let path = match step {
                    Step::Second => "/v1/account/signin/code",
                    _ => "/v1/account/join/code",
                };
                let body = json!({ "wait": wait, "code": *code, "launcher": true });
                signed(&post(&agent, path, None, &body)?)
            }),
            Step::ForgotCode => {
                let new = Zeroizing::new(self.text(Field::Password).to_owned());
                self.ask(move || {
                    let body = json!({ "wait": wait, "code": *code, "password": *new });
                    post(&agent, "/v1/account/forgot/code", None, &body)?;
                    Ok(Reply::Changed)
                })
            }
            Step::Server | Step::ServerCode | Step::Choose | Step::Own => match info {
                Some(info) => self.submit_to(step, agent, info.clone()),
                None => Task::none(),
            },
            Step::Account | Step::Waits => Task::none(),
        }
    }

    /// Sends what is typed for the server that is open.
    fn submit_to(&mut self, step: Step, agent: Agent, info: ServerInfo) -> Task<app::Message> {
        let typed = |field| Zeroizing::new(self.text(field).trim().to_owned());
        let password = Zeroizing::new(self.text(Field::Password).to_owned());
        let [email, code, login, name, invite] =
            [Field::Email, Field::Code, Field::Login, Field::Name, Field::Invite].map(typed);
        let (wait, claim) = (self.wait.clone(), self.claim.clone());
        match step {
            Step::Server if !Asks::of(Some(&info)).mail => self.ask(move || {
                let form = [("login", login.as_str()), ("password", &password), ("code", &invite)];
                let said = join(&agent, &info, "register", &form)?;
                Ok(Reply::Made(said["waits"] == true))
            }),
            Step::Server => self.ask(move || {
                let form = [
                    ("login", login.as_str()),
                    ("name", &name),
                    ("email", &email),
                    ("password", &password),
                    ("password2", &password),
                    ("code", &invite),
                ];
                let said = join(&agent, &info, "join", &form)?;
                Ok(Reply::Wait(Step::ServerCode, word(&said, "wait")?))
            }),
            Step::ServerCode => self.ask(move || {
                let form = [("wait", wait.as_str()), ("code", &code)];
                let said = join(&agent, &info, "join/code", &form)?;
                Ok(Reply::Made(said["waits"] == true))
            }),
            Step::Own => self.ask(move || {
                let form = [
                    ("claim", claim.as_str()),
                    ("username", &login),
                    ("password", &password),
                    ("code", &code),
                ];
                connect(&agent, &info, &form)
            }),
            _ => self.ask(move || {
                let form = [("claim", claim.as_str()), ("code", &invite)];
                match play::ask_network(&agent, &info, "network/new", &form) {
                    Ok(play::Entered::In(signed)) => Ok(Reply::In(Box::new(marked(signed)))),
                    Ok(play::Entered::New { .. }) => Err(Trouble::silent()),
                    Err(error) => Err(refused(error)),
                }
            }),
        }
    }
}

impl Launcher {
    pub fn takes_network(&self) -> bool {
        self.info.as_ref().is_some_and(is_taken)
    }

    /// The accounts here whose own sign-in is kept, to give to a Network player.
    fn own_accounts(&self) -> Vec<&str> {
        let server = self.server.as_deref().unwrap_or_default();
        let mut own: Vec<&str> = self.settings.accounts(server).collect();
        own.retain(|name| !self.settings.is_network(server, name));
        own
    }

    pub fn network_page(&mut self, message: Message) -> Task<app::Message> {
        match message {
            Message::Open(step) => {
                if self.network.step.is_none() {
                    self.network.close();
                }
                self.network.go(step)
            }
            Message::Close => {
                self.then_play = false;
                self.network.close();
                Task::none()
            }
            Message::Typed(field, typed) => {
                self.network.typed[field as usize].zeroize();
                self.network.typed[field as usize] = typed;
                Task::none()
            }
            Message::Show(shown) => {
                self.network.shown = shown;
                Task::none()
            }
            Message::Send => self.network.submit(&self.agent, self.info.as_ref()),
            Message::Use(name) => {
                let server = self.server.clone().unwrap_or_default();
                let token = kept::load(&server, &name);
                let (Some(token), Some(info)) = (token, self.info.clone()) else {
                    return self.network.go(Step::Own);
                };
                let (agent, claim) = (self.agent.clone(), self.network.claim.clone());
                self.network.ask(move || {
                    let form = [("claim", claim.as_str()), ("token", &token)];
                    let done = connect(&agent, &info, &form)?;
                    play::sign_out(&agent, &info, &token);
                    Ok(done)
                })
            }
            Message::Answered(number, answer) if number == self.network.asked => {
                self.network.working = false;
                match answer {
                    Ok(reply) => self.network_goes_on(reply),
                    Err(trouble) => self.network_stops(trouble),
                }
            }
            Message::Answered(..) => Task::none(),
            Message::Enter => {
                self.then_play = true;
                self.enter_network()
            }
            Message::Entered(server, answer) => {
                self.signing_in = false;
                let of = self.resuming.take();
                if self.server.as_ref() != Some(&server) {
                    return Task::none();
                }
                // The Network account now plays as somebody else here, or as nobody yet.
                let now = match &answer {
                    Ok(signed) => Some(Some(&signed.name)),
                    Err(Entry::New { .. }) => Some(None),
                    Err(Entry::Refused(_) | Entry::SignedOut(_)) => None,
                };
                if let (Some(of), Some(now)) = (&of, now)
                    && now != Some(of)
                {
                    self.forget(of);
                }
                match answer {
                    Ok(signed) => self.sign_in_answered(Ok(signed)),
                    Err(Entry::Refused(refused)) => self.sign_in_answered(Err(refused)),
                    Err(Entry::SignedOut(trouble)) => {
                        self.settings.network = None;
                        self.save();
                        let task = self.network_page(Message::Open(Step::SignIn));
                        self.network.trouble = Some(Trouble { over: false, ..trouble });
                        task
                    }
                    Err(Entry::New { claim, new }) => {
                        self.network.close();
                        (self.network.claim, self.network.new) = (claim, new);
                        self.network.go(Step::Choose)
                    }
                }
            }
            Message::SignOut => {
                if let Some(token) = token() {
                    let agent = self.agent.clone();
                    std::thread::spawn(move || {
                        let _ = post(&agent, "/v1/account/signout", Some(&token), &json!({}));
                    });
                }
                let gone = site().map_or(Ok(()), |site| kept::forget(site, MARK));
                self.drop_marked();
                self.settings.network = None;
                self.save();
                let task = self.network.go(Step::SignIn);
                self.network.trouble = gone.err().map(Trouble::plain);
                task
            }
            Message::Site => {
                if let Some(site) = site() {
                    app::open(site);
                }
                Task::none()
            }
        }
    }

    /// Forgets the accounts on every server that were played with the Network account.
    fn drop_marked(&mut self) {
        let all = self.settings.accounts.clone();
        for account in all.iter().filter(|one| is_marked(&one.server, &one.name)) {
            let _ = kept::forget(&account.server, &account.name);
            self.settings.drop_account(&account.server, &account.name);
        }
    }

    pub fn enter_network(&mut self) -> Task<app::Message> {
        let (Some(server), Some(info)) = (self.server.clone(), self.info.clone()) else {
            return Task::none();
        };
        if self.signing_in {
            return Task::none();
        }
        if self.settings.network.is_none() {
            return self.network_page(Message::Open(Step::SignIn));
        }
        (self.signing_in, self.trouble) = (true, None);
        let agent = self.agent.clone();
        work(move || send(Message::Entered(server, enter(&agent, &info).map(Box::new))))
    }

    fn network_goes_on(&mut self, reply: Reply) -> Task<app::Message> {
        match reply {
            Reply::Wait(step, wait) => {
                let task = self.network.go(step);
                self.network.wait = wait;
                task
            }
            Reply::SignedIn(token, username) => {
                let saved = site().map_or(Ok(()), |site| kept::save(site, MARK, &token));
                if let Err(why) = saved {
                    self.network.trouble = Some(Trouble::plain(why));
                    return Task::none();
                }
                self.settings.network = Some(username);
                self.save();
                let goes_on = self.then_play || (self.asks_name() && !self.servers.open);
                if self.takes_network() && goes_on {
                    self.network.close();
                    return self.enter_network();
                }
                self.network.go(Step::Account)
            }
            Reply::Changed => {
                let task = self.network.go(Step::SignIn);
                self.network.said = Some(t!("network.the_password_is_changed"));
                task
            }
            Reply::Made(true) => {
                self.network.close();
                self.network.go(Step::Waits)
            }
            Reply::Made(false) => {
                self.name = self.network.text(Field::Login).trim().to_owned();
                self.password = self.network.text(Field::Password).to_owned();
                self.name_hidden = true;
                self.network.close();
                self.sign_in()
            }
            Reply::In(signed) => {
                self.network.close();
                self.sign_in_answered(Ok(signed))
            }
        }
    }

    fn network_stops(&mut self, trouble: Trouble) -> Task<app::Message> {
        let back = match self.network.step {
            Some(Step::JoinCode) => Some(Step::Join),
            Some(Step::ForgotCode) => Some(Step::Forgot),
            Some(Step::Second) => Some(Step::SignIn),
            Some(Step::ServerCode) => Some(Step::Server),
            _ => None,
        };
        let task = match back.filter(|_| trouble.over) {
            Some(back) => self.network.go(back),
            None => trouble.field.map_or_else(Task::none, |field| operation::focus(field.id())),
        };
        let asks = trouble.code && !self.network.asks_code;
        self.network.asks_code |= trouble.code;
        self.network.trouble = Some(trouble);
        if asks { operation::focus(Field::Code.id()) } else { task }
    }
}

/// The sign-in of a server that takes Network accounts. It takes no others.
pub fn offer(app: &Launcher) -> Part<'_> {
    let free = !app.signing_in;
    let info = app.info.as_ref();
    let name = info.map_or(look::OURS, |info| &info.name);
    let is_in = app.settings.network.is_some();
    let main = match is_in {
        _ if app.signing_in => plain(t!("view.signing_in"), None),
        true => plain(t!("network.play_with_it"), free.then(|| send(Message::Enter))),
        false => {
            plain(t!("network.sign_in_with_it"), free.then(|| send(Message::Open(Step::SignIn))))
        }
    };
    let make = (!is_in).then(|| link(t!("network.create_one"), send(Message::Open(Step::Join))));
    column![
        strong(t!("network.play_on", name = look::short(name, 40)), 18.0),
        words(t!("network.one_account_for_many"), 14.0, look::INK_2),
        row![main].push(make).spacing(18).align_y(Alignment::Center),
    ]
    .spacing(12)
    .into()
}

fn labelled(field: Field, step: Step) -> &'static str {
    match field {
        Field::User if step == Step::Join => t!("network.username_to_choose"),
        Field::User => t!("network.username_or_email"),
        Field::Email => t!("network.email"),
        Field::Password if matches!(step, Step::Join | Step::Server) => {
            t!("network.password_to_choose")
        }
        Field::Password if step == Step::ForgotCode => t!("network.new_password"),
        Field::Password => t!("view.password"),
        Field::Code if matches!(step, Step::Second | Step::Own) => {
            t!("view.code_or_a_recovery_code")
        }
        Field::Code => t!("network.code"),
        Field::Login if step == Step::Server => t!("network.login_name_to_choose"),
        Field::Login => t!("view.login_name_not_your_in_game"),
        Field::Name => t!("network.in_game_name"),
        Field::Invite => t!("network.invite_code"),
    }
}

fn field(page: &Page, step: Step, field: Field) -> Part<'_> {
    let secret = match field {
        Field::Password => !page.shown,
        Field::Login => step == Step::Own && !page.shown,
        _ => false,
    };
    let input = text_input("", page.text(field))
        .id(field.id())
        .on_input_maybe((!page.working).then_some(move |typed| send(Message::Typed(field, typed))))
        .on_submit(send(Message::Send))
        .secure(secret)
        .padding([8, 12])
        .size(15)
        .style(look::field)
        .font(look::font())
        .width(Length::Fill);
    let trouble = page.trouble.as_ref().filter(|trouble| trouble.field == Some(field));
    column![words(labelled(field, step), 13.0, look::INK_2), input]
        .push(trouble.map(|trouble| words(trouble.why.as_str(), 14.0, look::BAD)))
        .spacing(3)
        .into()
}

pub fn view(app: &Launcher, step: Step) -> Part<'_> {
    let page = &app.network;
    let info = app.info.as_ref();
    let name = look::short(info.map_or(look::OURS, |info| &info.name), 40);
    let asks = Asks::of(info);
    let to = page.text(Field::Email).trim();
    let (title, about, does) = match step {
        Step::SignIn => (
            t!("network.title").into(),
            match app.takes_network() {
                true => t!("network.not_your_account_there", name),
                false => t!("network.one_account_for_many").into(),
            },
            t!("view.sign_in"),
        ),
        Step::Join => (
            t!("network.create_one").to_owned(),
            t!("network.about_joining").to_owned(),
            t!("network.send_me_a_code"),
        ),
        Step::Forgot => (
            t!("network.forgot").to_owned(),
            t!("network.about_forgetting").to_owned(),
            t!("network.send_me_a_code"),
        ),
        Step::JoinCode | Step::ServerCode => (
            t!("network.type_the_code").to_owned(),
            t!("network.we_sent_it_to", to = to),
            t!("network.create_the_account"),
        ),
        Step::ForgotCode => (
            t!("network.type_the_code").to_owned(),
            t!("network.if_it_has_one", to = page.text(Field::User).trim()),
            t!("network.change_the_password"),
        ),
        Step::Second => (
            t!("view.one_more_step").to_owned(),
            t!("network.code_from_your_app").to_owned(),
            t!("view.sign_in"),
        ),
        Step::Server => (
            t!("network.account_on", name),
            t!("network.goes_to_them_alone", name),
            match asks.mail {
                true => t!("network.send_me_a_code"),
                false => t!("network.create_the_account"),
            },
        ),
        Step::Waits => {
            (t!("network.account_on", name), t!("network.an_admin_lets_you_in").to_owned(), "")
        }
        Step::Choose => (
            t!("network.new_on", name),
            t!("network.about_choosing").to_owned(),
            t!("network.start_new_here"),
        ),
        Step::Own => (
            t!("network.account_you_have", name),
            t!("network.about_connecting").to_owned(),
            t!("network.use_this_account"),
        ),
        Step::Account => {
            let name = app.settings.network.as_deref();
            let name = name.map(|name| t!("network.signed_in_as", name = hidden(name)));
            (t!("network.title").to_owned(), name.unwrap_or_default(), "")
        }
    };
    let trouble = page.trouble.as_ref().filter(|trouble| trouble.field.is_none());
    let told = match (trouble, page.said) {
        (Some(trouble), _) => {
            let colour = if trouble.code { look::INK } else { look::BAD };
            Some(words(trouble.why.as_str(), 14.0, colour))
        }
        (None, said) => said.map(|said| words(said, 14.0, look::INK)),
    };
    let fields = page.fields(asks);
    let shows = fields.contains(&Field::Password);
    let mut form = Column::new().spacing(10);
    if step == Step::Choose {
        let own = app.own_accounts().into_iter().map(|name| {
            let label = t!("network.use_account", name = app.label(name));
            plain(label, (!page.working).then(|| send(Message::Use(name.to_owned()))))
        });
        let other = link(t!("network.i_have_one_here"), send(Message::Open(Step::Own)));
        form = form.extend(own).push(other);
    }
    form = form.extend(fields.into_iter().map(|one| field(page, step, one)));
    let tick = shows.then(|| {
        let tick = checkbox(page.shown)
            .label(t!("network.show_the_password"))
            .on_toggle(|shown| send(Message::Show(shown)))
            .size(18)
            .text_size(14)
            .style(look::check)
            .font(look::font());
        reach(tick, true)
    });
    let may = !page.working && page.is_full(asks);
    let label = if page.working { t!("account_view.working") } else { does };
    let go = match step {
        Step::Account | Step::Waits => None,
        Step::Choose if page.new.is_none() => None,
        _ => Some(plain(label, may.then(|| send(Message::Send)))),
    };
    let to = |label, step| link(label, send(Message::Open(step)));
    let mut foot = row![].push(go).spacing(18).align_y(Alignment::Center);
    foot = match step {
        Step::SignIn => foot
            .push(to(t!("network.create_one"), Step::Join))
            .push(to(t!("network.forgot"), Step::Forgot)),
        Step::Join | Step::Forgot | Step::Second => foot.push(to(t!("view.back"), Step::SignIn)),
        Step::JoinCode => foot.push(to(t!("view.back"), Step::Join)),
        Step::ForgotCode => foot.push(to(t!("view.back"), Step::Forgot)),
        Step::ServerCode => foot.push(to(t!("view.back"), Step::Server)),
        Step::Own => foot.push(to(t!("view.back"), Step::Choose)),
        Step::Account if app.settings.network.is_some() => foot
            .push(plain(t!("network.manage"), Some(send(Message::Site))))
            .push(link(t!("view.sign_out"), send(Message::SignOut))),
        _ => foot,
    };
    let close = plain(t!("view.close"), Some(send(Message::Close)));
    let about = (!about.is_empty()).then(|| words(about, 14.0, look::INK_2));
    let card = column![strong(title, 20.0)]
        .push(about)
        .push(told)
        .push(form)
        .push(tick)
        .push(row![container(foot.wrap()).width(Length::Fill), close].align_y(Alignment::Start))
        .spacing(12);
    // A small window with large text has less room than the longest form takes.
    let card = scrollable(card.padding(iced::Padding::from([5, 5]).right(18))).style(look::scroll);
    let card = container(card).id(keys::OVER).padding(19).width(Length::Fixed(560.0));
    let card = card.style(look::dialog);
    let dim = |_: &iced::Theme| look::painted(Color { a: 0.65, ..Color::BLACK });
    opaque(mouse_area(center(opaque(card)).padding(16).style(dim)))
}

/// A username that nobody can read off a stream: `an***`.
fn hidden(name: &str) -> String {
    let first: String = name.chars().take(2).collect();
    format!("{first}***")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{press, ready};

    fn joining(own: &std::path::Path) -> Launcher {
        let mut launcher = ready(own);
        // The tests run at once and share what Windows keeps.
        let folder = own.file_name().unwrap().to_string_lossy().replace('.', "");
        launcher.server = Some(format!("https://test-{folder}.invalid"));
        let info = launcher.info.as_mut().unwrap();
        info.network = site().map(str::to_owned);
        info.join = Some("open".into());
        launcher
    }

    fn tell(launcher: &mut Launcher, answer: Result<Reply, Trouble>) {
        let number = launcher.network.asked;
        let _ = launcher.update(send(Message::Answered(number, answer)));
    }

    fn typed(launcher: &mut Launcher, field: Field, text: &str) {
        let _ = launcher.update(send(Message::Typed(field, text.into())));
    }

    fn signed(name: &str, shown: Option<&str>) -> SignedIn {
        marked(SignedIn::made_up(name, shown))
    }

    #[test]
    fn a_network_account_is_made_and_plays() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = joining(own.path());
        assert!(launcher.offers_network());
        press(&mut launcher, "Create a Network account", "network-offer.png");
        typed(&mut launcher, Field::User, "someone");
        assert!(!launcher.network.is_full(Asks::of(None)), "it takes an address");
        typed(&mut launcher, Field::Email, "someone@example.org");
        typed(&mut launcher, Field::Password, "correct horse");
        press(&mut launcher, "Email me a code", "network-join.png");
        assert!(launcher.network.working);
        tell(&mut launcher, Ok(Reply::Wait(Step::JoinCode, "w".into())));
        assert_eq!(launcher.network.step, Some(Step::JoinCode));
        typed(&mut launcher, Field::Code, "123456");
        let wrong =
            Trouble { field: Some(Field::Code), ..Trouble::plain("This code is not right.") };
        tell(&mut launcher, Err(wrong));
        press(&mut launcher, "", "network-join-code.png");
        let over = Trouble { over: true, ..Trouble::plain("That took too long. Start again.") };
        tell(&mut launcher, Err(over));
        assert_eq!(launcher.network.step, Some(Step::Join));
        press(&mut launcher, "", "network-join-again.png");

        // Signed in and new on the server.
        launcher.settings.network = Some("someone".into());
        let _ = launcher.update(send(Message::Close));
        press(&mut launcher, "", "network-offer-in.png");
        let server = launcher.server.clone().unwrap();
        let new = Entry::New { claim: "c".into(), new: Some(true) };
        launcher.signing_in = true;
        let _ = launcher.update(send(Message::Entered(server.clone(), Err(new))));
        assert_eq!(launcher.network.step, Some(Step::Choose));
        assert!(!launcher.network.is_full(Asks::of(None)), "it takes an invite");
        press(&mut launcher, "I have an account here", "network-choose.png");
        typed(&mut launcher, Field::Login, "anna");
        typed(&mut launcher, Field::Password, "old horse 1");
        press(&mut launcher, "Use this account", "network-own.png");
        let why = Trouble { code: true, ..Trouble::plain("Type the code from your app.") };
        tell(&mut launcher, Err(why));
        assert_eq!(launcher.network.fields(Asks::of(None)), [Field::Code]);
        assert_eq!(launcher.network.text(Field::Password), "old horse 1");
        press(&mut launcher, "", "network-own-code.png");

        let _ = launcher.update(send(Message::Answered(
            launcher.network.asked,
            Ok(Reply::In(Box::new(signed("anna", Some("Anna"))))),
        )));
        assert_eq!((launcher.accounts(), launcher.network.step), (vec!["anna"], None));
        assert!(is_marked(&server, "anna"));
        press(&mut launcher, "", "network-in.png");

        // Another Network account plays as somebody else, so the first one goes.
        launcher.resuming = Some("anna".into());
        let other = Ok(Box::new(signed("nw_1", None)));
        let _ = launcher.update(send(Message::Entered(server.clone(), other)));
        assert_eq!(launcher.accounts(), ["nw_1"]);
        assert!(!is_marked(&server, "anna"));

        let ended = Trouble { over: true, ..Trouble::plain(t!("network.signed_out")) };
        launcher.then_play = true;
        let _ =
            launcher.update(send(Message::Entered(server.clone(), Err(Entry::SignedOut(ended)))));
        assert_eq!(launcher.network.step, Some(Step::SignIn));
        assert_eq!(launcher.accounts(), ["nw_1"], "a new sign-in plays it again");
        press(&mut launcher, "", "network-ended.png");
        assert!(launcher.then_play);
        press(&mut launcher, "Close", "network-ended-close.png");
        assert!(!launcher.then_play, "closed, so nothing starts later");

        let _ = launcher.update(send(Message::SignOut));
        assert!(launcher.accounts().is_empty() && !is_marked(&server, "nw_1"));
        assert_eq!(launcher.settings.network, None);
    }

    #[test]
    fn a_network_players_account_page_asks_no_password() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = joining(own.path());
        launcher.info.as_mut().unwrap().account = true;
        launcher.settings.network = Some("someone".into());
        let server = launcher.server.clone().unwrap();
        let _ = launcher.sign_in_answered(Ok(Box::new(signed("nw_2", Some("Bert")))));
        let _ = launcher.update(app::Message::Account(crate::account::Message::Show));
        assert!(launcher.account.by_network);
        assert_eq!(launcher.account.working, Some(crate::account::Act::Open));
        press(&mut launcher, "", "network-account-tab.png");
        let _ = launcher.update(app::Message::Account(crate::account::Message::Of("x".into())));
        let _ = kept::forget(&server, "nw_2");

        launcher.servers = crate::servers::tests::servers();
        press(&mut launcher, "Network account", "network-servers-tab.png");
        assert_eq!(launcher.network.step, Some(Step::Account));
    }

    #[test]
    fn a_server_shows_only_the_accounts_it_takes() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = joining(own.path());
        launcher.info.as_mut().unwrap().network = None;
        let server = launcher.server.clone().unwrap();
        let mut old = SignedIn::made_up("carl", Some("Carl"));
        old.token = Some(Zeroizing::new("t".to_owned()));
        let _ = launcher.sign_in_answered(Ok(Box::new(old)));
        assert_eq!(launcher.accounts(), ["carl"]);
        launcher.servers = crate::servers::tests::servers();
        press(&mut launcher, "", "network-none.png");

        launcher.info.as_mut().unwrap().network = site().map(str::to_owned);
        assert!(launcher.accounts().is_empty() && launcher.offers_network());
        assert_eq!(launcher.own_accounts(), ["carl"], "it can be connected");
        let _ = launcher.sign_in_answered(Ok(Box::new(signed("nw_3", Some("Dora")))));
        assert_eq!(launcher.accounts(), ["nw_3"]);
        launcher.servers.open = false;
        press(&mut launcher, "", "network-only.png");
        launcher.info.as_mut().unwrap().network = None;
        assert_eq!(launcher.accounts(), ["carl"]);
        for name in ["carl", "nw_3"] {
            let _ = kept::forget(&server, name);
        }
    }

    #[test]
    fn a_servers_own_account_is_made_in_the_launcher() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = joining(own.path());
        launcher.info.as_mut().unwrap().network = None;
        assert!(!launcher.offers_network());
        launcher.info.as_mut().unwrap().join = Some("invite".into());
        press(&mut launcher, "Create an account", "network-own-form.png");
        assert_eq!(launcher.network.step, Some(Step::Server));
        for (field, text) in [
            (Field::Login, "anna"),
            (Field::Name, "Anna"),
            (Field::Email, "someone@example.org"),
            (Field::Password, "correct horse"),
        ] {
            typed(&mut launcher, field, text);
        }
        let full = |invite| launcher.network.is_full(Asks { invite, mail: true });
        assert!(!full(true) && full(false));
        press(&mut launcher, "", "network-server.png");
        keys::tests::each_look(|shade, size, look| {
            let _ = launcher.update(app::Message::Shade(shade));
            let theme = launcher.theme.clone();
            let mut window = keys::tests::Window::new(crate::view::view(&launcher), size);
            window.save(&theme, &format!("network-server-{look}"));
        });
        tell(&mut launcher, Ok(Reply::Wait(Step::ServerCode, "w".into())));
        press(&mut launcher, "", "network-server-code.png");
        tell(&mut launcher, Ok(Reply::Made(false)));
        assert!(launcher.signing_in && launcher.network.step.is_none());
        assert_eq!(launcher.name, "anna");

        let _ = launcher.update(send(Message::Open(Step::Server)));
        tell(&mut launcher, Ok(Reply::Made(true)));
        press(&mut launcher, "Close", "network-waits.png");
        assert_eq!(launcher.network.step, None);
    }

    #[test]
    fn a_server_without_mail_takes_a_name_and_a_password() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = joining(own.path());
        let listens = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let login = format!("http://{}", listens.local_addr().unwrap());
        let info = launcher.info.as_mut().unwrap();
        (info.network, info.join, info.sign_up, info.login) = (None, None, None, login);
        info.make_account = Some("invite".into());
        press(&mut launcher, "Create an account", "network-plain-form");
        assert_eq!(launcher.network.step, Some(Step::Server));
        for (field, text) in [(Field::Login, "anna"), (Field::Password, "correct horse")] {
            typed(&mut launcher, field, text);
        }
        assert!(!launcher.network.is_full(Asks::of(launcher.info.as_ref())));
        typed(&mut launcher, Field::Invite, "ABCD-EFGH");
        press(&mut launcher, "", "network-plain");
        launcher.info.as_mut().unwrap().make_account = Some("open".into());
        press(&mut launcher, "", "network-plain-open");

        let info = launcher.info.clone().unwrap();
        let ask = |status: &'static str, body: &'static str| {
            let server = listens.try_clone().unwrap();
            let served = std::thread::spawn(move || {
                use std::io::{BufRead, BufReader, Read, Write};
                let (stream, _) = server.accept().unwrap();
                let mut read = BufReader::new(stream);
                let (mut head, mut long) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    read.read_line(&mut line).unwrap();
                    if let Some(size) = line.to_lowercase().strip_prefix("content-length:") {
                        long = size.trim().parse().unwrap();
                    }
                    if line == "\r\n" {
                        break;
                    }
                    head += &line;
                }
                let mut form = vec![0; long];
                read.read_exact(&mut form).unwrap();
                let size = body.len();
                let answer = format!(
                    "HTTP/1.1 {status}\r\ncontent-length: {size}\r\nconnection: close\r\n\r\n{body}"
                );
                read.get_mut().write_all(answer.as_bytes()).unwrap();
                (head.lines().next().unwrap().to_owned(), String::from_utf8(form).unwrap())
            });
            let form = [("login", "anna"), ("password", "correct horse"), ("code", "")];
            let said = join(&launcher.agent, &info, "register", &form);
            (said, served.join().unwrap())
        };
        let (said, (line, form)) = ask("200 OK", r#"{"waits":false}"#);
        assert_eq!(said.ok().unwrap()["waits"], false);
        assert_eq!(line, "POST /launcher/register HTTP/1.1");
        assert!(form.starts_with("login=anna&password=correct"), "{form}");
        let taken =
            r#"{"field":"login","why":"username-taken","error":"The login name is taken."}"#;
        let trouble = ask("400 Bad Request", taken).0.err().unwrap();
        assert_eq!((trouble.field, trouble.over), (Some(Field::Login), false));
        assert_eq!(trouble.why, t!("network.username_taken"));
        let spent = r#"{"field":"code","why":null,"error":"Sign-up needs an invite code."}"#;
        let trouble = ask("400 Bad Request", spent).0.err().unwrap();
        assert_eq!(trouble.field, Some(Field::Invite));
        assert_eq!(trouble.why, "Sign-up needs an invite code.");
    }

    #[test]
    fn only_its_own_network_is_trusted() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = joining(own.path());
        launcher.info.as_mut().unwrap().network = Some("https://other.example.org".into());
        assert!(!launcher.offers_network());
        let info = launcher.info.clone().unwrap();
        assert!(pass(&launcher.agent, &info).is_err_and(|trouble| !trouble.over));
        let _ = launcher.update(send(Message::Open(Step::Account)));
        launcher.settings.network = Some("someone".into());
        press(&mut launcher, "", "network-account.png");
        assert_eq!(hidden("someone"), "so***");
        let _ = launcher.update(send(Message::Open(Step::SignIn)));
        keys::tests::each_look(|shade, size, look| {
            let _ = launcher.update(app::Message::Shade(shade));
            let theme = launcher.theme.clone();
            let mut window = keys::tests::Window::new(crate::view::view(&launcher), size);
            window.save(&theme, &format!("network-sign-in-{look}"));
        });
        press(&mut launcher, "I forgot my password", "network-sign-in.png");
        press(&mut launcher, "", "network-forgot.png");
    }
}
