#![windows_subsystem = "windows"]

#[macro_use]
mod texts;

mod account;
mod account_view;
mod ahead;
mod apart;
mod app;
mod assign;
mod bug;
mod client;
mod discord;
mod files;
mod hidden;
mod home;
mod install;
mod kept;
mod keys;
mod link;
mod log;
mod look;
mod mix;
mod mods;
mod mods_view;
mod moving;
mod network;
mod one;
mod pc;
mod play;
mod profiles;
mod rules;
mod scene;
mod seasons;
mod server;
mod servers;
mod settings;
mod share;
mod shots;
mod uninstall;
mod update;
mod view;

pub const VERSION: &str = "2026.12.30b";

fn main() -> iced::Result {
    log_panics();
    let own = settings::own_folder();
    pc::shut(&own);
    texts::pick(settings::language(&own));
    // First, so that nothing in a link counts as another argument.
    let link = link::asked(pc::arguments());
    if let Some(link) = &link {
        if let Err(error) = link::hand_over(&own, link) {
            log::Log::new(&own).error(&format!("The link was not handed over: {error}"), &[]);
        }
    } else if uninstall::asked() {
        uninstall::run();
        return Ok(());
    }
    if install::settle() {
        return Ok(());
    }
    let updated = link.is_none() && update::just_updated();
    let wait = std::time::Duration::from_secs(if updated { 15 } else { 0 });
    let _alone = match one::claim(&own, wait) {
        Ok(Some(alone)) => alone,
        Ok(None) => return Ok(()),
        Err(why) => {
            log::Log::new(&own).error(&why, &[]);
            pc::tell(rfd::MessageLevel::Error, &why);
            return Ok(());
        }
    };
    app::run()
}

fn log_panics() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        log::Log::new(&settings::own_folder()).error(&format!("The launcher broke: {panic}"), &[]);
        before(panic);
    }));
}
