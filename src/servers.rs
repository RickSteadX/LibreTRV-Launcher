//! The Servers tab: the servers that the Network lists, the player's favourites and the ones played
//! last. Favourites and the last ones stay on this PC. The Network is told what is searched, never
//! who asks.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use iced::widget::image::Handle;
use iced::widget::{
    Column, button, column, container, image, row, scrollable, stack, text_editor, text_input,
};
use iced::{Alignment, ContentFit, Length, Task};
use serde::Deserialize;
use ureq::Agent;

use crate::app::{self, Launcher, work};
use crate::keys::reach;
use crate::look::{self, strong, words};
use crate::server;
use crate::settings::Saved;
use crate::view::{Part, link, plain, steady, tab};

/// The Network that this launcher was built for; without one there is no tab.
pub const NETWORK: Option<&str> = option_env!("LIBRETRV_NETWORK");

const ANSWER_MAX: u64 = 1024 * 1024;
const PICTURE_MAX: u64 = 2 * 1024 * 1024;
/// How long the player rests before the search goes out.
const REST: Duration = Duration::from_millis(350);
const SLOWEST: Duration = Duration::from_secs(2);
/// A row of the list with the space below it.
const ROW: f32 = 92.0;
/// Most servers shown at once.
const MOST: usize = 500;

pub const LIST: &str = "servers";

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Listing {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub address: String,
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub players: u32,
    #[serde(default)]
    pub max: u32,
    #[serde(default)]
    pub files: String,
    #[serde(default)]
    pub build: String,
    #[serde(default)]
    pub open: bool,
    #[serde(default)]
    pub verified: bool,
    #[serde(default)]
    pub online: bool,
    pub logo: Option<String>,
    pub banner: Option<String>,
}

impl Listing {
    /// One that the Network does not know, from what this PC remembers.
    fn remembered(saved: &Saved) -> Self {
        Self {
            id: saved.id.clone(),
            name: saved.name.clone(),
            address: saved.address.clone(),
            description: String::new(),
            game: String::new(),
            region: String::new(),
            language: String::new(),
            tags: Vec::new(),
            players: 0,
            max: 0,
            files: String::new(),
            build: String::new(),
            open: true,
            verified: false,
            online: false,
            logo: None,
            banner: None,
        }
    }

    pub fn saved(&self) -> Saved {
        let (id, address) = (self.id.clone(), self.address.clone());
        Saved { id, address, name: self.name.clone() }
    }

    /// Whether the player is warned before the launcher takes the server's files.
    pub fn is_unchecked(&self) -> bool {
        !self.verified || self.files == "own"
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Page {
    pub servers: Vec<Listing>,
    #[serde(default)]
    pub found: usize,
    #[serde(default)]
    pub pages: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Popular,
    New,
    Favourites,
    Recent,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Only {
    Verified,
    Open,
    Playing,
}

const REASONS: [&str; 5] = ["harmful-files", "fake-players", "imitation", "offensive", "other"];
const REGIONS: [&str; 7] =
    ["africa", "asia", "europe", "middle-east", "north-america", "oceania", "south-america"];

fn region(key: &str) -> &'static str {
    match key {
        "africa" => t!("servers.africa"),
        "asia" => t!("servers.asia"),
        "europe" => t!("servers.europe"),
        "middle-east" => t!("servers.middle_east"),
        "north-america" => t!("servers.north_america"),
        "oceania" => t!("servers.oceania"),
        "south-america" => t!("servers.south_america"),
        _ => "",
    }
}

fn reason(key: &str) -> &'static str {
    match key {
        "harmful-files" => t!("servers.harmful_files"),
        "fake-players" => t!("servers.fake_players"),
        "imitation" => t!("servers.imitation"),
        "offensive" => t!("servers.offensive"),
        _ => t!("servers.other"),
    }
}

/// A report about a server while it is written.
#[derive(Default)]
struct Report {
    reason: Option<&'static str>,
    said: text_editor::Content,
    sending: bool,
    told: Option<Result<(), String>>,
}

#[derive(Default)]
pub struct Servers {
    pub open: bool,
    network: Option<String>,
    view: View,
    typed: String,
    tag: Option<String>,
    region: Option<&'static str>,
    only: Vec<Only>,
    /// Which question the shown answer is to; an answer to an earlier one is dropped.
    asked: u64,
    asking: bool,
    page: usize,
    shown: Page,
    trouble: Option<String>,
    pictures: BTreeMap<String, Option<Handle>>,
    pings: BTreeMap<String, Option<u32>>,
    /// The servers that the player has.
    pub known: Vec<String>,
    /// The pictures and pings under way.
    under_way: BTreeSet<String>,
    /// The first and last row in sight.
    sight: (usize, usize),
    /// The server whose page is open.
    about: Option<Listing>,
    report: Option<Report>,
    /// The server that the player is warned of before it opens.
    pub warned: Option<Listing>,
}

#[derive(Clone)]
pub enum Message {
    Show,
    View(View),
    Typed(String),
    Rested(u64),
    Again,
    Tag(Option<String>),
    Region(Option<&'static str>),
    Only(Only),
    More,
    Listed(u64, Result<Page, String>),
    Scrolled(f32, f32),
    Pinged(String, Option<u32>),
    Pictured(String, Option<Handle>),
    Star(Saved),
    About(Option<Box<Listing>>),
    Join(Box<Listing>),
    /// Opens the server after the warning, or not.
    Anyway(bool),
    Report,
    Reason(&'static str),
    Say(text_editor::Action),
    Send,
    Sent(Result<(), String>),
}

fn send(message: Message) -> app::Message {
    app::Message::Servers(message)
}

fn escaped(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(byte.into()),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn read<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    serde_json::from_slice(bytes).map_err(|_| t!("servers.the_list_cannot_be_read").to_owned())
}

/// What the Network says of the `saved` servers; one that it does not know is shown as it was.
fn look_up(agent: &Agent, network: &str, saved: &[Saved]) -> Result<Page, String> {
    let mut servers = Vec::new();
    for one in saved {
        let plain = !one.id.is_empty() && one.id.bytes().all(|b| b.is_ascii_alphanumeric());
        let url = format!("{network}/v1/servers/{}", one.id);
        let found = if plain { server::found(agent, &url, ANSWER_MAX)? } else { None };
        let found = found.and_then(|bytes| read::<Listing>(&bytes).ok());
        servers.push(found.unwrap_or_else(|| Listing::remembered(one)));
    }
    Ok(Page { found: servers.len(), pages: 1, servers })
}

/// Whether `ip` is on the internet. Others are timed only for the player's own servers, so that a list cannot look around at home.
fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            let inside = ip.is_private() || ip.is_loopback() || ip.is_link_local();
            let special = a == 0 || a >= 224 || (a == 100 && (64..128).contains(&b));
            !(inside || special || ip.is_documentation())
        }
        IpAddr::V6(ip) => ip.segments()[0] & 0xe000 == 0x2000,
    }
}

/// The middle of three connections to `game` in milliseconds.
fn ping(game: &str, known: bool) -> Option<u32> {
    let place = game.to_socket_addrs().ok()?.find(|at| known || is_public(at.ip()))?;
    let mut times: Vec<Duration> = (0..3)
        .filter_map(|_| {
            let start = Instant::now();
            TcpStream::connect_timeout(&place, SLOWEST).ok().map(|_| start.elapsed())
        })
        .collect();
    times.sort();
    let middle = times.get(times.len() / 2)?;
    u32::try_from(middle.as_millis()).ok().map(|ms| ms.max(1))
}

impl Servers {
    pub fn new() -> Self {
        let network = NETWORK.map(|at| at.trim_end_matches('/').to_owned());
        Self { network: network.filter(|at| !at.is_empty()), sight: (0, 5), ..Self::default() }
    }

    pub fn is_there(&self) -> bool {
        self.network.is_some()
    }

    /// The listed server at `address`.
    pub fn at(&self, address: &str) -> Option<&Listing> {
        self.shown.servers.iter().chain(&self.about).find(|one| one.address == address)
    }

    fn url(&self, network: &str) -> String {
        let sort = match self.view {
            View::New => "new",
            View::All => "name",
            _ => "popular",
        };
        let mut url = format!("{network}/v1/servers?sort={sort}&page={}", self.page);
        let typed = self.typed.trim();
        if !typed.is_empty() {
            url += &format!("&q={}", escaped(typed));
        }
        if let Some(tag) = &self.tag {
            url += &format!("&tags={}", escaped(tag));
        }
        if let Some(region) = self.region {
            url += &format!("&region={region}");
        }
        for only in &self.only {
            url += match only {
                Only::Verified => "&verified=true",
                Only::Open => "&open=true",
                Only::Playing => "&not_empty=true",
            };
        }
        url
    }

    /// Asks for the list from its start, or for its next page.
    fn ask(&mut self, agent: &Agent, saved: &[Saved], more: bool) -> Task<app::Message> {
        let Some(network) = self.network.clone() else { return Task::none() };
        self.page = if more { self.page + 1 } else { 0 };
        if !more {
            (self.shown, self.sight) = (Page::default(), (0, 5));
        }
        self.asked += 1;
        (self.asking, self.trouble) = (true, None);
        let (agent, number, url) = (agent.clone(), self.asked, self.url(&network));
        let own = matches!(self.view, View::Favourites | View::Recent).then(|| saved.to_vec());
        work(move || {
            let page = match own {
                Some(saved) => look_up(&agent, &network, &saved),
                None => server::get(&agent, &url, ANSWER_MAX).and_then(|bytes| read(&bytes)),
            };
            send(Message::Listed(number, page))
        })
    }

    /// Fetches the pictures of the servers in sight, and times the way to them.
    fn see(&mut self, agent: &Agent, pings: bool) -> Task<app::Message> {
        let Some(network) = self.network.clone() else { return Task::none() };
        let (first, last) = self.sight;
        let mut jobs = Vec::new();
        let rows = self.shown.servers.iter().skip(first).take(last + 1 - first);
        let rows = rows.map(|one| (one, one.logo.as_ref()));
        let about = self
            .about
            .iter()
            .flat_map(|one| [one.logo.as_ref(), one.banner.as_ref()].map(|picture| (one, picture)));
        for (one, picture) in rows.chain(about) {
            if let Some(path) = picture.filter(|path| path.starts_with("/v1/pictures/"))
                && !self.pictures.contains_key(path)
                && self.under_way.insert(path.clone())
            {
                let (agent, path) = (agent.clone(), path.clone());
                let url = format!("{network}{path}");
                jobs.push(work(move || {
                    let bytes = server::get(&agent, &url, PICTURE_MAX).ok();
                    let shown = bytes.and_then(|bytes| look::picture(&bytes));
                    send(Message::Pictured(path, shown))
                }));
            }
            if pings
                && one.online
                && !one.game.is_empty()
                && !self.pings.contains_key(&one.id)
                && self.under_way.insert(one.id.clone())
            {
                let (id, game) = (one.id.clone(), one.game.clone());
                let known = self.known.contains(&one.address);
                jobs.push(work(move || {
                    let time = ping(&game, known);
                    send(Message::Pinged(id, time))
                }));
            }
        }
        Task::batch(jobs)
    }

    fn report_it(&mut self, agent: &Agent) -> Task<app::Message> {
        let (Some(network), Some(about), Some(report)) =
            (&self.network, &self.about, &mut self.report)
        else {
            return Task::none();
        };
        let Some(reason) = report.reason.filter(|_| !report.sending) else { return Task::none() };
        (report.sending, report.told) = (true, None);
        let said: String = report.said.text().trim().chars().take(1000).collect();
        let body = serde_json::json!({ "reason": reason, "words": said }).to_string();
        let url = format!("{network}/v1/servers/{}/report", about.id);
        let agent = agent.clone();
        work(move || {
            let sent = agent.post(&url).header("Content-Type", "application/json").send(&body);
            let done = match sent {
                Ok(answer) if answer.status().is_success() => Ok(()),
                Ok(answer) if answer.status() == 429 => Err(t!("servers.too_many").to_owned()),
                _ => Err(t!("servers.was_not_sent").to_owned()),
            };
            send(Message::Sent(done))
        })
    }

    /// `saved` are the servers of the view that is open, when it is one of this PC's own.
    pub fn update(
        &mut self,
        message: Message,
        agent: &Agent,
        saved: &[Saved],
        pings: bool,
    ) -> Task<app::Message> {
        match message {
            Message::Show => {
                self.open = true;
                (self.about, self.report, self.warned) = (None, None, None);
                self.pings.clear();
                return self.ask(agent, saved, false);
            }
            Message::View(view) => {
                self.view = view;
                return self.ask(agent, saved, false);
            }
            Message::Typed(typed) => {
                self.typed = typed.chars().take(60).collect();
                self.asked += 1;
                let number = self.asked;
                return work(move || {
                    std::thread::sleep(REST);
                    send(Message::Rested(number))
                });
            }
            Message::Rested(number) if number == self.asked => {
                return self.ask(agent, saved, false);
            }
            Message::Rested(_) => {}
            Message::Again => {
                self.pings.clear();
                return self.ask(agent, saved, false);
            }
            Message::Tag(tag) => {
                (self.tag, self.about) = (tag, None);
                if matches!(self.view, View::Favourites | View::Recent) {
                    self.view = View::Popular;
                }
                return self.ask(agent, saved, false);
            }
            Message::Region(region) => {
                self.region = region;
                return self.ask(agent, saved, false);
            }
            Message::Only(only) => {
                match self.only.iter().position(|one| *one == only) {
                    Some(at) => drop(self.only.remove(at)),
                    None => self.only.push(only),
                }
                return self.ask(agent, saved, false);
            }
            Message::More => return self.ask(agent, saved, true),
            Message::Listed(number, page) if number == self.asked => {
                self.asking = false;
                match page {
                    Ok(page) => {
                        let known: BTreeSet<String> =
                            self.shown.servers.iter().map(|one| one.address.clone()).collect();
                        let new = page.servers.into_iter();
                        self.shown.servers.extend(new.filter(|one| !known.contains(&one.address)));
                        self.shown.servers.truncate(MOST);
                        (self.shown.found, self.shown.pages) = (page.found, page.pages);
                        return self.see(agent, pings);
                    }
                    Err(why) => self.trouble = Some(why),
                }
            }
            Message::Listed(..) => {}
            Message::Scrolled(top, high) => {
                let row = |at: f32| (at / ROW).max(0.0) as usize;
                let sight = (row(top), row(top + high));
                if self.sight != sight {
                    self.sight = sight;
                    return self.see(agent, pings);
                }
            }
            Message::Pinged(id, time) => {
                self.under_way.remove(&id);
                self.pings.insert(id, time);
            }
            Message::Pictured(path, picture) => {
                self.under_way.remove(&path);
                self.pictures.insert(path, picture);
            }
            Message::About(about) => {
                (self.about, self.report) = (about.map(|about| *about), None);
                return self.see(agent, pings);
            }
            Message::Report => self.report = Some(Report::default()),
            Message::Reason(reason) => {
                if let Some(report) = &mut self.report {
                    report.reason = Some(reason);
                }
            }
            Message::Say(action) => {
                if let Some(report) = &mut self.report {
                    report.said.perform(action);
                }
            }
            Message::Send => return self.report_it(agent),
            Message::Sent(done) => {
                if let Some(report) = &mut self.report {
                    (report.sending, report.told) = (false, Some(done));
                }
            }
            // The launcher does these itself.
            Message::Star(_) | Message::Join(_) | Message::Anyway(_) => {}
        }
        Task::none()
    }

    /// The servers of this PC that the view needs.
    pub fn needs<'a>(&self, message: &Message, app: &'a crate::settings::Settings) -> &'a [Saved] {
        let view = if let Message::View(view) = message { *view } else { self.view };
        match view {
            View::Favourites => &app.favourites,
            View::Recent => &app.recent,
            _ => &[],
        }
    }
}

pub fn heading(app: &Launcher) -> Option<Part<'_>> {
    let there = app.servers.is_there();
    there.then(|| tab(t!("servers.servers"), app.servers.open, send(Message::Show)))
}

fn sideways<'a>(tabs: impl Into<Part<'a>>) -> Part<'a> {
    let bar = scrollable::Scrollbar::new().width(4).scroller_width(4);
    let line = scrollable(container(tabs).padding([5, 3]));
    let line = line.direction(scrollable::Direction::Horizontal(bar)).style(look::scroll);
    container(line).width(Length::Fill).into()
}

/// The server's logo, or its first letter.
fn logo<'a>(app: &Launcher, one: &Listing) -> Part<'a> {
    let size = 52.0;
    let own = one.logo.as_ref().and_then(|path| app.servers.pictures.get(path)?.clone());
    match own {
        Some(own) => image(own).width(size).height(size).into(),
        None => {
            let first: String = one.name.chars().take(1).flat_map(char::to_uppercase).collect();
            let empty = container(strong(first, 24.0)).center(size);
            empty.style(look::filled(look::FIELD)).into()
        }
    }
}

fn players<'a>(one: &Listing) -> Part<'a> {
    if !one.online {
        return words(t!("servers.offline"), 14.0, look::INK_2).into();
    }
    let count = match one.max {
        // The server sets no limit.
        0 => one.players.to_string(),
        max => t!("servers.of", players = one.players, max = max),
    };
    strong(count, 15.0).into()
}

fn time<'a>(app: &Launcher, one: &Listing) -> Part<'a> {
    let said = match app.servers.pings.get(&one.id) {
        Some(Some(ms)) => t!("servers.ms", ms = ms),
        _ => String::new(),
    };
    words(said, 14.0, look::INK_2).into()
}

fn star<'a>(app: &Launcher, one: &Listing) -> Part<'a> {
    let on = app.settings.is_favourite(&one.address);
    let (icon, does) = if on {
        ("\u{e735}", t!("servers.take_out_of_favourites"))
    } else {
        ("\u{e734}", t!("servers.add_to_favourites"))
    };
    let icon = look::label(icon).size(17).font(iced::Font::with_name("Segoe MDL2 Assets"));
    let press = send(Message::Star(one.saved()));
    let star = button(icon).padding([8, 6]).style(look::link).on_press(press);
    crate::view::hint(reach(star, true), does)
}

fn join<'a>(app: &Launcher, one: &Listing) -> Part<'a> {
    let now = app.server.as_ref() == Some(&one.address);
    let label = if now { t!("servers.open_now") } else { t!("servers.join") };
    let press = (!now && app.may_switch()).then(|| send(Message::Join(Box::new(one.clone()))));
    plain(label, press)
}

fn verified<'a>(one: &Listing) -> Option<Part<'a>> {
    one.verified.then(|| words(t!("servers.verified"), 13.0, look::MARK).into())
}

fn send_network(message: crate::network::Message) -> app::Message {
    app::Message::Network(message)
}

fn listing<'a>(app: &Launcher, one: &Listing) -> Part<'a> {
    let press = send(Message::About(Some(Box::new(one.clone()))));
    let name = button(look::label(look::short(&one.name, 40)).size(16)).padding(0);
    let name = reach(name.style(look::link).on_press(press), true);
    let name = row![name].push(verified(one)).spacing(10).align_y(Alignment::Center);
    let about = if one.description.is_empty() { &one.address } else { &one.description };
    let line = |said: String, colour| {
        words(said, 13.0, colour).wrapping(iced::widget::text::Wrapping::None)
    };
    let mut facts = vec![region(&one.region).to_owned()];
    facts.extend(one.tags.iter().cloned());
    facts.retain(|fact| !fact.is_empty());
    let middle = column![name, line(look::short(about, 90), look::INK)]
        .push(line(look::short(&facts.join(", "), 90), look::INK_2))
        .spacing(2);
    let whole = row![
        logo(app, one),
        container(middle).width(Length::Fill).clip(true),
        container(players(one)).align_right(Length::Fixed(84.0)),
        container(time(app, one)).align_right(Length::Fixed(60.0)),
        star(app, one),
        join(app, one),
    ];
    container(whole.spacing(12).align_y(Alignment::Center))
        .padding([0, 14])
        .height(ROW - 8.0)
        .align_y(Alignment::Center)
        .style(look::card)
        .into()
}

fn filters(app: &Launcher) -> Part<'_> {
    let servers = &app.servers;
    let only = [
        (t!("servers.verified"), Only::Verified),
        (t!("servers.no_invite_needed"), Only::Open),
        (t!("servers.someone_plays"), Only::Playing),
    ];
    let only =
        only.map(|(label, one)| tab(label, servers.only.contains(&one), send(Message::Only(one))));
    let regions = REGIONS.map(|one| {
        let on = servers.region == Some(one);
        tab(region(one), on, send(Message::Region((!on).then_some(one))))
    });
    let tag = servers.tag.as_ref().map(|tag| {
        let label = t!("servers.without_tag", tag = tag);
        tab(label, true, send(Message::Tag(None)))
    });
    sideways(row![].push(tag).extend(only).extend(regions).spacing(6))
}

fn about<'a>(app: &'a Launcher, one: &'a Listing) -> Part<'a> {
    let banner = one.banner.as_ref().and_then(|path| app.servers.pictures.get(path)?.clone());
    let banner = banner.map(|banner| {
        container(image(banner).width(Length::Fill).content_fit(ContentFit::Contain))
            .max_width(760.0)
    });
    let title = row![
        logo(app, one),
        column![
            row![strong(look::short(&one.name, 40), 20.0)]
                .push(verified(one))
                .spacing(10)
                .align_y(Alignment::Center),
            words(look::short(&one.address, 80), 13.0, look::INK_2),
        ]
        .width(Length::Fill),
        star(app, one),
        join(app, one),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    let tags = one.tags.iter().map(|tag| tab(tag, false, send(Message::Tag(Some(tag.clone())))));
    let tags = (!one.tags.is_empty()).then(|| sideways(row(tags).spacing(6)));
    let files = match one.files.as_str() {
        "official" => t!("servers.official_files"),
        "own" => t!("servers.own_files"),
        _ => t!("servers.no_files"),
    };
    let way = if one.open { t!("servers.no_invite_needed") } else { t!("servers.invite_needed") };
    let place = [region(&one.region), &one.language];
    let place: Vec<&str> = place.into_iter().filter(|part| !part.is_empty()).collect();
    let facts = [place.join(", "), one.build.clone(), files.to_owned(), way.to_owned()];
    let facts = facts.into_iter().filter(|fact| !fact.is_empty());
    let facts = facts.map(|fact| words(fact, 14.0, look::INK_2).into());
    let numbers = row![players(one), time(app, one)].spacing(16);
    let foot: Option<Part> = match &app.servers.report {
        _ if one.id.is_empty() => None,
        None => Some(link(t!("servers.report_this_server"), send(Message::Report))),
        Some(report) => Some(report_form(report)),
    };
    let all = column![link(t!("servers.back_to_the_list"), send(Message::About(None))), title]
        .push(banner)
        .push(numbers)
        .push((!one.description.is_empty()).then(|| words(&one.description, 15.0, look::INK)))
        .push(tags)
        .push(Column::with_children(facts).spacing(3))
        .push(foot)
        .spacing(12);
    let all = scrollable(all.padding(iced::Padding::from(5).right(16))).style(look::scroll);
    container(all.width(Length::Fill).height(Length::Fill)).padding([10, 23]).into()
}

fn report_form(report: &Report) -> Part<'_> {
    if report.told == Some(Ok(())) {
        return words(t!("servers.thank_you"), 15.0, look::INK).into();
    }
    let reasons =
        REASONS.map(|one| tab(reason(one), report.reason == Some(one), send(Message::Reason(one))));
    let said = text_editor(&report.said)
        .on_action(|action| send(Message::Say(action)))
        .placeholder(t!("servers.what_is_wrong"))
        .height(90)
        .size(15)
        .font(look::font())
        .style(look::editor);
    let ready = report.reason.is_some() && !report.sending;
    let trouble = report.told.as_ref().and_then(|told| told.as_ref().err());
    column![strong(t!("servers.report_this_server"), 16.0), sideways(row(reasons).spacing(6))]
        .push(said)
        .push(trouble.map(|why| words(why, 14.0, look::BAD)))
        .push(steady(t!("servers.send"), ready.then(|| send(Message::Send))))
        .spacing(8)
        .into()
}

fn warning(one: &Listing) -> Part<'_> {
    let said = column![
        strong(t!("servers.files_are_not_checked"), 20.0),
        words(t!("servers.they_come_from_the_host", name = one.name), 15.0, look::INK),
        words(look::short(&one.address, 80), 14.0, look::INK_2),
        row![
            plain(t!("servers.back"), Some(send(Message::Anyway(false)))),
            plain(t!("servers.join_anyway"), Some(send(Message::Anyway(true)))),
        ]
        .spacing(10),
    ];
    let dialog = container(said.spacing(12)).padding(22).max_width(520.0).style(look::dialog);
    iced::widget::opaque(
        container(dialog).center(Length::Fill).padding(20).style(look::filled(look::GROUND)),
    )
}

pub fn view(app: &Launcher) -> Part<'_> {
    let page = match &app.servers.about {
        Some(one) => about(app, one),
        None => list(app),
    };
    match &app.servers.warned {
        Some(one) => stack![page, warning(one)].into(),
        None => page,
    }
}

fn list(app: &Launcher) -> Part<'_> {
    let servers = &app.servers;
    let views = [
        (t!("servers.popular"), View::Popular),
        (t!("servers.new"), View::New),
        (t!("servers.favourites"), View::Favourites),
        (t!("servers.recent"), View::Recent),
        (t!("servers.all"), View::All),
    ];
    let views =
        views.map(|(label, view)| tab(label, servers.view == view, send(Message::View(view))));
    let own = matches!(servers.view, View::Favourites | View::Recent);
    let again = (!servers.asking).then(|| send(Message::Again));
    let top = row![sideways(row(views).spacing(6)), steady(t!("servers.look_again"), again)];
    let account = send_network(crate::network::Message::Open(crate::network::first(app)));
    let top = top.push(app.takes_network().then(|| link(t!("network.title"), account)));
    let field = text_input(t!("servers.search"), &servers.typed)
        .id("servers-search")
        .on_input(|typed| send(Message::Typed(typed)))
        .on_submit(send(Message::Again))
        .padding([8, 12])
        .size(15)
        .style(look::field)
        .font(look::font());
    let rows = servers.shown.servers.iter().map(|one| listing(app, one));
    let more = !own && servers.page + 1 < servers.shown.pages && servers.shown.servers.len() < MOST;
    let more = more.then(|| {
        let press = (!servers.asking).then(|| send(Message::More));
        steady(t!("servers.show_more"), press)
    });
    let said = match () {
        () if servers.trouble.is_some() => None,
        () if servers.asking && servers.shown.servers.is_empty() => Some(t!("servers.looking")),
        () if !servers.shown.servers.is_empty() => None,
        () => Some(match servers.view {
            View::Favourites => t!("servers.no_favourites"),
            View::Recent => t!("servers.no_recent"),
            _ => t!("servers.none_found"),
        }),
    };
    let rows = Column::with_children(rows).push(more).spacing(8);
    let rows = scrollable(rows.padding(iced::Padding::ZERO.right(16)))
        .id(LIST)
        .on_scroll(|at| send(Message::Scrolled(at.absolute_offset().y, at.bounds().height)))
        .style(look::scroll)
        .width(Length::Fill)
        .height(Length::Fill);
    let all = column![top.spacing(12).align_y(Alignment::Center)]
        .push((!own).then_some(field))
        .push((!own).then(|| filters(app)))
        .push(servers.trouble.as_deref().map(|why| words(why, 14.0, look::BAD)))
        .push(said.map(|said| words(said, 15.0, look::INK_2)))
        .push(rows)
        .spacing(8);
    container(all).padding([10, 28]).into()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const PAGE: &str = r#"{"servers": [
        {"id": "a1", "name": "LibreTRV", "description": "A calm place to build and farm.",
         "address": "https://login.example.org", "game": "play.example.org:6560",
         "region": "europe", "language": "en", "tags": ["PvE", "Building"], "players": 12,
         "max": 100, "typical": 9.5, "login": "own", "files": "official", "build": "STABLE-103",
         "version": "0.1.0", "open": true, "verified": true, "online": true, "listed_at": 1,
         "logo": "/v1/pictures/aa", "banner": "/v1/pictures/bb"},
        {"id": "b2", "name": "Red Hill", "description": "", "address": "https://red.example.net",
         "game": "red.example.net:6560", "region": "asia", "language": "ja", "tags": ["PvP"],
         "players": 3, "max": 20, "files": "own", "build": "STABLE-103", "open": false,
         "verified": false, "online": true}],
        "found": 60, "pages": 2, "players": 15}"#;

    pub fn page() -> Page {
        serde_json::from_str(PAGE).unwrap()
    }

    pub fn servers() -> Servers {
        Servers {
            network: Some("https://network.example.org".into()),
            open: true,
            ..Servers::new()
        }
    }

    impl Servers {
        pub fn number(&self) -> u64 {
            self.asked
        }

        pub fn time(&mut self, id: &str, ms: u32) {
            self.pings.insert(id.into(), Some(ms));
        }
    }

    #[test]
    fn a_question_holds_what_is_picked() {
        let mut servers = servers();
        servers.typed = " red & hill ".into();
        servers.tag = Some("Fresh start".into());
        servers.region = Some("asia");
        servers.only = vec![Only::Verified];
        assert_eq!(
            servers.url("https://n.example.org"),
            "https://n.example.org/v1/servers?sort=popular&page=0&q=red%20%26%20hill\
             &tags=Fresh%20start&region=asia&verified=true"
        );
    }

    #[test]
    fn an_old_answer_is_dropped() {
        let (mut servers, agent) = (servers(), server::agent());
        let _ = servers.update(Message::View(View::New), &agent, &[], false);
        let first = servers.asked;
        let _ = servers.update(Message::View(View::All), &agent, &[], false);
        let _ = servers.update(Message::Listed(first, Ok(page())), &agent, &[], false);
        assert!(servers.shown.servers.is_empty() && servers.asking);
        let _ = servers.update(Message::Listed(servers.asked, Ok(page())), &agent, &[], false);
        assert_eq!((servers.shown.servers.len(), servers.asking), (2, false));
        assert!(servers.at("https://red.example.net").is_some_and(Listing::is_unchecked));
        assert!(servers.at("https://login.example.org").is_some_and(|one| !one.is_unchecked()));
    }

    #[test]
    fn only_the_internet_is_timed() {
        for home in
            ["127.0.0.1", "192.168.1.1", "10.0.0.1", "100.64.0.1", "0.0.0.0", "::1", "fd00::1"]
        {
            assert!(!is_public(home.parse().unwrap()), "{home}");
        }
        assert!(is_public("1.1.1.1".parse().unwrap()));
        let here = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let game = here.local_addr().unwrap().to_string();
        assert_eq!(ping(&game, false), None);
        assert!(ping(&game, true).is_some(), "a server that the player has");
    }
}
