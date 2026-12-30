//! Starting and ending the app of an instance, and what is installed there.

use super::cli::{self, Cli};
use super::secrets::Secrets;
use super::server::Server;
use super::session::ApksimSession;
use super::{hosting, instance, libs, tree};
use crate::android::artifacts;
use crate::call::Call;
use crate::types::*;
use std::time::Duration;

const POLL: Duration = Duration::from_millis(8);

/// The options of `am start` that the CLI takes too, each with a name and a value after it.
const EXTRAS: [&str; 5] = ["-e", "--es", "--ez", "--ei", "--ef"];

fn check_extras(arguments: &[String], call: &Call) -> Outcome<()> {
    if arguments.chunks(3).all(|extra| extra.len() == 3 && EXTRAS.contains(&extra[0].as_str())) {
        return Ok(());
    }
    Err(DriverFailure::unsupported(format!("{}: apksim takes no launch arguments but extras", call.label()))
        .with_hint("write each as `--es`, `--ez`, `--ei`, or `--ef`, then its name, then its value"))
}

/// The app whose activity is in front, from `dumpsys activity activities`.
fn resumed(activities: &str) -> Option<&str> {
    let line = activities.lines().find_map(|line| line.trim().strip_prefix("mResumedActivity: ActivityRecord{"))?;
    line.split_whitespace().find_map(|word| word.split_once('/')).map(|(package, _)| package).filter(|package| instance::is_package(package))
}

/// Whether the activity in front has nothing left to do for its start.
fn is_idle(activities: &str) -> bool {
    activities.lines().any(|line| line.contains("idle=true") && line.contains("topResumed=true"))
}

/// What an app is asked to show once it is up.
enum First<'a> {
    /// The activity a launcher would start.
    Entry(String),
    Link(&'a str),
}

impl ApksimSession {
    /// The app in front, or `None` when none runs.
    pub(super) fn front(&mut self, call: &Call) -> Outcome<Option<ForegroundAppInfo>> {
        let activities = match self.control.read_text("dumpsys activity activities", call) {
            Err(failure) if failure.code == DriverErrorCode::AppNotOpen => return Ok(None),
            activities => activities?,
        };
        Ok(resumed(&activities).map(|package| self.about(package)))
    }

    fn about(&self, package: &str) -> ForegroundAppInfo {
        ForegroundAppInfo { bundle_id: package.to_owned(), name: self.app_names.get(package).cloned().flatten(), pid: None }
    }

    pub(super) fn launch_app(&mut self, params: &AppOpenParams, call: &Call) -> Outcome<ForegroundAppInfo> {
        if !params.environment.is_empty() {
            return Err(DriverFailure::unsupported(format!("{}: Android starts an app with no environment of its own; pass launch arguments", call.label())));
        }
        check_extras(&params.arguments, call)?;
        let front = self.front(call)?.map(|front| front.bundle_id);
        let package = params
            .bundle_id
            .clone()
            .or_else(|| front.clone().filter(|_| params.url.is_some()))
            .ok_or_else(|| DriverFailure::invalid_argument(format!("{}: no app runs in the apksim instance, so name the one to open", call.label())))?;
        let directory = self.instance.require_app(&package, call)?;
        if !params.relaunch && front.as_ref() == Some(&package) {
            match &params.url {
                Some(url) => self.send_link(&package, url, &params.arguments, call)?,
                None if params.arguments.is_empty() => {}
                None => {
                    return Err(DriverFailure::unsupported(format!("{}: a running app takes no launch arguments", call.label()))
                        .with_hint("relaunch the app to start it with them"));
                }
            }
            return Ok(self.about(&package));
        }
        let cli = Cli::find(call)?;
        libs::unpack(&directory, call).map_err(|error| {
            let broken = |error| DriverFailure::engine(format!("{}: could not unpack the native libraries of {package}: {error}", call.label()));
            error.downcast::<DriverFailure>().unwrap_or_else(broken)
        })?;
        let ended = self.stop(call)?;
        self.start(&cli, &package, params, call).map_err(|failure| if ended { failure.delivered() } else { failure })?;
        Ok(self.about(&package))
    }

    /// Starts the app in an engine of this session's own. One that does not come up is ended again.
    fn start(&mut self, cli: &Cli, package: &str, params: &AppOpenParams, call: &Call) -> Outcome<()> {
        self.last_report = self.instance.last_report();
        // A link names the screen it opens, so only a start without one needs the activity a launcher would start.
        let first = match (&params.url, self.host(cli, package, call)?) {
            (Some(url), _) => First::Link(url),
            (None, Some(entry)) => First::Entry(entry),
            (None, None) => {
                return Err(DriverFailure::unsupported(format!("{}: {package} has no activity that starts it", call.label()))
                    .with_hint("apksim starts the activity a launcher would: give the app one with the action MAIN, or open a link it takes"));
            }
        };
        let socket = self.instance.server_socket();
        // An engine that was killed leaves its socket behind, and the next one cannot listen there.
        let _ = std::fs::remove_file(&socket);
        self.engine = Some(cli.start(&socket, &self.instance, call)?);
        self.wait_until_up(package, &first, &params.arguments, call).map_err(|failure| {
            // An app that crashes on its way up is gone for the command that asked for its screen before the engine has ended.
            let failure = if failure.code == DriverErrorCode::AppNotOpen && self.has_crashed(call) { self.crashed(package, call) } else { failure };
            self.server = None;
            self.engine = None;
            failure.delivered()
        })
    }

    /// Makes this driver's server an instrumentation of the app, which is how it gets to run inside it, and answers with the
    /// activity the app starts with, if it has one. The server's APK names one app, so it is installed anew for another.
    fn host(&mut self, cli: &Cli, package: &str, call: &Call) -> Outcome<Option<String>> {
        if let Some((_, entry)) = self.hosted.as_ref().filter(|(hosted, _)| hosted == package) {
            return Ok(entry.clone());
        }
        let apps = cli.list(&self.instance, call)?;
        let entry = apps.iter().find(|app| app.info.bundle_id == package).and_then(|app| app.entry.clone());
        let server = apps.iter().find(|app| app.info.bundle_id == artifacts::PACKAGE);
        let is_current = |server: &&cli::App| server.version_code == u64::from(artifacts::version_code());
        if !server.is_some_and(|server| is_current(&server) && server.target.as_deref() == Some(package)) {
            // An install that is cut short may have gone through, and the server is then no longer for the app it was for.
            self.hosted = None;
            // Another version may be newer, which nothing replaces in place.
            if server.is_some_and(|server| !is_current(&server)) {
                cli.uninstall(artifacts::PACKAGE, &self.instance, call)?;
            }
            self.install_server(cli, package, call)?;
        }
        self.hosted = Some((package.to_owned(), entry.clone()));
        Ok(entry)
    }

    fn install_server(&self, cli: &Cli, package: &str, call: &Call) -> Outcome<()> {
        let unwritten =
            |error: &dyn std::fmt::Display| DriverFailure::engine(format!("{}: could not write the APK of the automation server: {error}", call.label()));
        let apk = hosting::apk(package).ok_or_else(|| unwritten(&"its manifest is none this driver knows"))?;
        let path = self.instance.directory.join("e2e-server.apk");
        std::fs::write(&path, apk).map_err(|error| unwritten(&error))?;
        let installed = cli.install(&path.to_string_lossy(), &self.instance, call);
        let _ = std::fs::remove_file(&path);
        installed.map(drop)
    }

    fn wait_until_up(&mut self, package: &str, first: &First, extras: &[String], call: &Call) -> Outcome<()> {
        let (mut has_settings, mut is_asked) = (false, false);
        loop {
            if self.engine.as_ref().is_none_or(|engine| engine.has_ended()) {
                return Err(self.crashed(package, call));
            }
            if self.server.is_none()
                && let Some(mut server) = Server::connect(&self.instance.server_socket(), call)?
            {
                // The server answers once the app has done starting. Before that the engine starts no activity for good.
                match server.greet(call) {
                    Ok(()) => self.server = Some(server),
                    Err(failure) if failure.code == DriverErrorCode::AppNotOpen => {}
                    Err(failure) => return Err(failure),
                }
            }
            let answers = self.server.is_some() && self.control.answers(call)?;
            if answers && !has_settings {
                // Before the first screen, so that a turn does not start it anew.
                self.restore_settings(call)?;
                has_settings = true;
            }
            if has_settings && !is_asked {
                // The app opens on a link alone, not on its first screen and then on the link.
                match first {
                    First::Link(url) => self.send_link(package, url, extras, call)?,
                    First::Entry(entry) => self.send_start(package, entry, extras, call)?,
                }
                is_asked = true;
            }
            if is_asked && self.is_up(package, call).unwrap_or(false) {
                return Ok(());
            }
            call.wait(POLL).map_err(|failure| match failure.code {
                DriverErrorCode::Timeout => DriverFailure::new(failure.code, format!("{}: {package} did not show its first screen in time", call.label())),
                _ => failure,
            })?;
        }
    }

    /// Asks for the app's first screen, as a launcher does.
    fn send_start(&mut self, package: &str, entry: &str, extras: &[String], call: &Call) -> Outcome<()> {
        let activity = format!("{package}/{entry}");
        let mut words = vec!["start", "-W", "-n", &activity];
        words.extend(extras.iter().map(String::as_str));
        let refused = || DriverFailure::engine(format!("{}: {package} did not start {entry}", call.label()));
        self.control.deliver(&format!("am {}", serde_json::Value::from(words)), refused, call).map(drop)
    }

    fn is_up(&self, package: &str, call: &Call) -> Outcome<bool> {
        let windows = tree::listed(&self.control.read("windows", call)?, call)?;
        Ok(windows.iter().any(|window| window.is_up(package)) && is_idle(&self.control.read_text("dumpsys activity activities", call)?))
    }

    fn crashed(&self, package: &str, call: &Call) -> DriverFailure {
        if self.instance.last_report() == self.last_report {
            return DriverFailure::engine(format!("{}: apksim ended before {package} came up, and left no crash report", call.label()))
                .with_hint(format!("see what it says with `{}`", cli::start_line(&self.instance.server_socket(), &self.instance)));
        }
        let reason = self.instance.crash_reason().unwrap_or_else(|| "the report gives no reason".to_owned());
        DriverFailure::engine(format!("{}: {package} crashed as it started: {reason}", call.label()))
            .with_hint(format!("the report is {}; an app that runs on an emulator can still crash in apksim", self.instance.crash_report().display()))
    }

    fn send_link(&mut self, package: &str, url: &str, extras: &[String], call: &Call) -> Outcome<()> {
        // With no package named, a link the app does not take opens in the browser of this machine.
        let mut words = vec!["start", "-W", "-a", "android.intent.action.VIEW", "-c", "android.intent.category.BROWSABLE", "-d", url, "-p", package];
        words.extend(extras.iter().map(String::as_str));
        let command = format!("am {}", serde_json::Value::from(words));
        let refused =
            || DriverFailure::engine(format!("{}: {package} has no screen that takes the link", call.label())).with_hint("check the app's intent filters");
        self.control.deliver(&command, refused, call).map(drop)
    }

    /// Ends the app that runs, whoever started it. True when one did. A call that is over by now leaves it running.
    pub(super) fn stop(&mut self, call: &Call) -> Outcome<bool> {
        call.check()?;
        let server = self.server.take();
        let own = self.engine.take().map(|engine| engine.stop(&self.instance, server, call)).is_some();
        let other = self.control.listens();
        if other {
            cli::quit(&self.instance, call)?;
        }
        self.secrets = Secrets::default();
        self.frames = None;
        Ok(own || other)
    }

    pub(super) fn stop_app(&mut self, package: &str, call: &Call) -> Outcome<()> {
        let front = self.front(call)?;
        // One with no activity in front is about to end, or hangs.
        if front.is_none_or(|front| front.bundle_id == package) {
            self.stop(call)?;
        }
        Ok(())
    }

    pub(super) fn install(&mut self, params: &AppInstallParams, call: &Call) -> Outcome<InstalledAppInfo> {
        if !params.path.to_ascii_lowercase().ends_with(".apk") {
            return Err(DriverFailure::invalid_argument(format!("{}: {} is no APK, which is all that apksim installs", call.label(), params.path)));
        }
        std::fs::File::open(&params.path)
            .map_err(|error| DriverFailure::invalid_argument(format!("{}: could not read {}: {error}", call.label(), params.path)))?;
        let cli = Cli::find(call)?;
        // The installer waits for a running app, and does not say so.
        let stopped = self.stop(call)?;
        // An app that is installed anew can start with another activity.
        self.hosted = None;
        let old = params.bundle_id.as_deref().filter(|package| params.reinstall && self.instance.app(package).is_some());
        let changed = stopped || old.is_some();
        old.map_or(Ok(()), |package| cli.uninstall(package, &self.instance, call)).map_err(|failure| if stopped { failure.delivered() } else { failure })?;
        let package = cli.install(&params.path, &self.instance, call).map_err(|failure| if changed { failure.delivered() } else { failure })?;
        if params.reinstall && old.is_none() {
            self.wipe(&package, call).map_err(DriverFailure::delivered)?;
        }
        let apps = self.installed_apps(call).map_err(DriverFailure::delivered)?;
        Ok(apps.into_iter().find(|app| app.bundle_id == package).unwrap_or(InstalledAppInfo { bundle_id: package, name: None, version: None, system: false }))
    }

    pub(super) fn remove_app(&mut self, package: &str, call: &Call) -> Outcome<bool> {
        if self.instance.app(package).is_none() {
            return Ok(false);
        }
        let cli = Cli::find(call)?;
        let stopped = self.stop(call)?;
        self.hosted = None;
        cli.uninstall(package, &self.instance, call).map(|()| true).map_err(|failure| if stopped { failure.delivered() } else { failure })
    }

    pub(super) fn installed_apps(&mut self, call: &Call) -> Outcome<Vec<InstalledAppInfo>> {
        // The CLI creates the instance it is asked about.
        if !self.instance.directory.is_dir() {
            return Ok(Vec::new());
        }
        let apps = Cli::find(call)?.list(&self.instance, call)?;
        // This driver's server is no app of the user's.
        let apps: Vec<InstalledAppInfo> = apps.into_iter().map(|app| app.info).filter(|app| app.bundle_id != artifacts::PACKAGE).collect();
        self.app_names = apps.iter().map(|app| (app.bundle_id.clone(), app.name.clone())).collect();
        Ok(apps)
    }

    /// A call that ended while its app was stopped or installed deletes nothing.
    fn wipe(&self, package: &str, call: &Call) -> Outcome<()> {
        call.check()?;
        self.instance.clear_data(package).map_err(|error| DriverFailure::engine(format!("{}: could not clear the data of {package}: {error}", call.label())))
    }

    pub(super) fn clear_data(&mut self, package: &str, call: &Call) -> Outcome<()> {
        self.instance.require_app(package, call)?;
        self.stop_app(package, call)?;
        self.wipe(package, call).map_err(DriverFailure::delivered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::android::adb::tests::call;
    use crate::android::apksim::cli::tests::scripted;

    #[test]
    fn the_server_is_installed_for_the_app_that_starts_and_only_when_it_is_not_there() {
        let directory = std::env::temp_dir().join(format!("e2e-apksim-host-{}", std::process::id()));
        let (list, log, cut) = (directory.join("list.json"), directory.join("log"), directory.join("cut"));
        let script = "echo \"$4\" >> '{log}'\ncase \"$4\" in\nlist) cat '{list}';;\ninstall) [ -e '{cut}' ] && exit 1; echo 'Success: dev.e2e.android';;\nesac";
        let script = script.replace("{log}", &log.display().to_string()).replace("{list}", &list.display().to_string());
        let cli = scripted(&directory, &script.replace("{cut}", &cut.display().to_string()));
        let instance = instance::Instance { name: "demo".into(), directory: directory.clone() };
        let mut session = ApksimSession::open(instance, AndroidCoordinates::Px, &call(5000)).unwrap();
        // What the CLI is asked for an app, with the server there in a version and for an app, or not at all. A session that
        // `forgets` has installed or removed an app since.
        let mut asked = |package: &str, server: Option<(u64, &str)>, forgets: bool| {
            let activities = serde_json::json!([{ "name": "dev.app.Main", "main": true, "launcher": true }]);
            let mut apps = vec![serde_json::json!({ "packageName": "dev.app", "activities": activities }), serde_json::json!({ "packageName": "dev.bare" })];
            apps.extend(server.map(|(version, target)| {
                serde_json::json!({ "packageName": artifacts::PACKAGE, "versionCode": version, "instrumentations": [{ "targetPackage": target }] })
            }));
            std::fs::write(&list, serde_json::Value::from(apps).to_string()).unwrap();
            let _ = std::fs::remove_file(&log);
            if forgets {
                session.hosted = None;
            }
            let entry = session.host(&cli, package, &call(30_000)).map_err(|failure| failure.code);
            (entry, std::fs::read_to_string(&log).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" "))
        };
        let (current, main) = (u64::from(artifacts::version_code()), || Ok(Some("dev.app.Main".to_owned())));
        assert_eq!(asked("dev.app", None, false), (main(), "list install".into()));
        assert_eq!(asked("dev.app", None, false), (main(), String::new()), "the same app again needs no look");
        assert_eq!(asked("dev.bare", Some((current, "dev.app")), false), (Ok(None), "list install".into()), "a launcher starts no activity of it");
        assert_eq!(asked("dev.app", Some((current, "dev.app")), true), (main(), "list".into()));
        assert_eq!(asked("dev.app", Some((current, "dev.other")), true), (main(), "list install".into()), "a server runs in the one app it names");
        assert_eq!(asked("dev.app", Some((current + 1, "dev.app")), true), (main(), "list uninstall install".into()), "no install replaces a newer one");

        // An install that says nothing of how it ended may have gone through, and the server then names the other app.
        std::fs::write(&cut, "").unwrap();
        assert_eq!(asked("dev.bare", Some((current, "dev.app")), false), (Err(DriverErrorCode::EngineFailure), "list install".into()));
        std::fs::remove_file(&cut).unwrap();
        assert_eq!(asked("dev.app", Some((current, "dev.bare")), false), (main(), "list install".into()), "the app it was for is looked at anew");
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn an_app_that_no_launcher_starts_is_started_by_a_link_and_by_nothing_else() {
        let directory = std::env::temp_dir().join(format!("e2e-apksim-bare-{}", std::process::id()));
        let (log, ran) = (directory.join("log"), directory.join("ran"));
        let server = serde_json::json!({ "packageName": artifacts::PACKAGE, "versionCode": artifacts::version_code(), "instrumentations": [{ "targetPackage": "dev.bare" }] });
        let apps = serde_json::json!([{ "packageName": "dev.bare" }, server]);
        // An engine that ends as it starts, which is as far as an app gets here. It writes down what it was started with.
        let script = "echo \"$4\" >> '{log}'\n[ \"$4\" = list ] && echo '{apps}'\n[ \"$4\" = run ] && shift 3 && printf '%s\\n' \"$@\" > '{ran}'";
        let script = script.replace("{log}", &log.display().to_string()).replace("{apps}", &apps.to_string());
        let cli = scripted(&directory, &script.replace("{ran}", &ran.display().to_string()));
        let instance = instance::Instance { name: "demo".into(), directory: directory.clone() };
        let mut session = ApksimSession::open(instance, AndroidCoordinates::Px, &call(5000)).unwrap();
        let mut started = |url: Option<&str>| {
            let url = url.map(str::to_owned);
            let params = AppOpenParams { bundle_id: Some("dev.bare".into()), url, relaunch: true, arguments: Vec::new(), environment: Default::default() };
            let _ = std::fs::remove_file(&log);
            let failure = session.start(&cli, "dev.bare", &params, &call(30_000)).unwrap_err();
            ((failure.code, std::fs::read_to_string(&log).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ")), failure.hint)
        };
        assert_eq!(started(None).0, (DriverErrorCode::UnsupportedCapability, "list".into()), "no engine starts for no screen");
        let (ended, hint) = started(Some("bare://item"));
        assert_eq!(ended, (DriverErrorCode::EngineFailure, "run".into()), "a link names its own screen");
        let (ran, hint) = (std::fs::read_to_string(&ran).unwrap(), hint.unwrap_or_default());
        assert!(ran.lines().all(|word| hint.contains(word)), "the engine that ended was started with {ran:?}, and the hint is: {hint}");
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_launch_takes_whole_extras_and_nothing_else() {
        let call = Call::new("openApp", Duration::from_secs(5), crate::call::CancelToken::default());
        let check = |words: &[&str]| check_extras(&words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>(), &call).map_err(|failure| failure.code);
        assert_eq!(check(&["--es", "mode", "--fresh", "--ez", "on", "true"]), Ok(()));
        for words in [&["--fresh"][..], &["--es", "mode"], &["--es", "mode", "a", "--instance", "other", "b"]] {
            assert_eq!(check(words), Err(DriverErrorCode::UnsupportedCapability), "{words:?}");
        }
    }

    #[test]
    fn an_app_is_up_once_its_window_is_drawn_and_its_activity_idles() {
        let call = Call::new("openApp", Duration::from_secs(5), crate::call::CancelToken::default());
        let activities = include_str!("fixtures/comp-dumpsys_activity_activities.reply");
        assert_eq!(resumed(activities), Some("dev.e2e.examples.compose"));
        assert!(is_idle(activities) && !is_idle(&activities.replace("idle=true", "idle=false")));
        let (_, windows) = include_str!("fixtures/comp-windows.reply").split_once('\n').unwrap();
        let is_up = |answer: &str, package| tree::listed(answer.as_bytes(), &call).unwrap().iter().any(|window| window.is_up(package));
        assert!(is_up(windows, "dev.e2e.examples.compose") && !is_up(windows, "dev.e2e.examples"));
        assert!(!is_up(&windows.replace("\"drawsFinished\": 1", "\"drawsFinished\": 0"), "dev.e2e.examples.compose"));
    }
}
