//! iPhones and iPads as CoreDevice sees them, through `devicectl`.

use super::session::Host;
use super::simctl::{inspect, not_installed};
use super::tool::{self, Output};
use crate::call::Call;
use crate::types::*;
use serde_json::Value;
use std::net::IpAddr;
use std::process::Command;

/// Xcode 27 moved every field under `properties`, and keeps the older places for now; Xcode 26 has the older ones alone.
#[derive(Clone, Debug, PartialEq)]
pub struct Phone {
    pub udid: String,
    pub name: String,
    pub model: String,
    pub os_version: Option<String>,
    pub paired: bool,
    /// `None` when CoreDevice does not know, as for a phone it cannot reach.
    pub developer_mode: Option<bool>,
    /// Whether the services of the developer disk image run.
    pub developer_services: Option<bool>,
    /// CoreDevice's word for the connection: `connected`, `disconnected` while no tunnel is up, or `unavailable`.
    state: String,
}

fn text<'a>(device: &'a Value, places: [&str; 2]) -> Option<&'a str> {
    places.iter().find_map(|place| device.pointer(place)?.as_str()).filter(|text| !text.is_empty())
}

impl Phone {
    /// `None` for what is no iPhone or iPad: a watch, or one of the simulators that Xcode 27 lists too.
    fn read(device: &Value) -> Option<Self> {
        let real = text(device, ["/properties/hardware/reality", "/hardwareProperties/reality"]) == Some("physical");
        let platform = text(device, ["/properties/hardware/platform", "/hardwareProperties/platform"])?;
        if !real || !matches!(platform, "iOS" | "iPadOS") {
            return None;
        }
        let name = text(device, ["/properties/state/name", "/deviceProperties/name"]);
        let model = text(device, ["/properties/hardware/marketingName", "/hardwareProperties/marketingName"]).unwrap_or("iPhone");
        let developer_mode = match device.pointer("/properties/state/developerModeStatus") {
            Some(Value::Object(status)) => Some(status.contains_key("enabled")),
            Some(Value::String(status)) => Some(status == "enabled"),
            _ => text(device, ["/deviceProperties/developerModeStatus"; 2]).map(|status| status == "enabled"),
        };
        Some(Self {
            udid: text(device, ["/properties/hardware/udid", "/hardwareProperties/udid"])?.to_owned(),
            name: name.unwrap_or(model).to_owned(),
            model: model.to_owned(),
            os_version: text(device, ["/properties/software/osVersionNumber/stringValue", "/deviceProperties/osVersionNumber"]).map(str::to_owned),
            paired: text(device, ["/properties/connection/pairingState", "/connectionProperties/pairingState"]) == Some("paired"),
            developer_mode,
            developer_services: device.pointer("/deviceProperties/ddiServicesAvailable").and_then(Value::as_bool),
            state: text(device, ["/properties/connection/state", "/connectionProperties/tunnelState"]).unwrap_or("unavailable").to_owned(),
        })
    }

    pub fn reachable(&self) -> bool {
        self.paired && self.state != "unavailable"
    }

    pub fn info(&self) -> DeviceInfo {
        DeviceInfo {
            id: self.udid.clone(),
            name: self.name.clone(),
            platform: Platform::Ios,
            kind: DeviceKind::Device,
            backend: DeviceBackend::IosXctest,
            os_version: self.os_version.clone(),
            booted: self.reachable(),
        }
    }

    /// What stops a session on the phone, if anything does.
    pub fn obstacle(&self) -> Option<DriverFailure> {
        let name = &self.name;
        if !self.paired {
            return Some(DriverFailure::engine(format!("{name} is not paired with this Mac")).with_hint("connect it with a cable, unlock it, and tap Trust"));
        }
        if !self.reachable() {
            return Some(
                DriverFailure::engine(format!("{name} is not connected"))
                    .with_hint("connect it with a cable, or to this Mac's Wi-Fi, and unlock it")
                    .retryable(),
            );
        }
        if self.developer_mode == Some(false) {
            return Some(
                DriverFailure::engine(format!("Developer Mode is off on {name}"))
                    .with_hint("on the device: Settings, Privacy & Security, Developer Mode, then restart it"),
            );
        }
        None
    }
}

fn phones_in(listed: &Value) -> Vec<Phone> {
    listed.pointer("/result/devices").and_then(Value::as_array).into_iter().flatten().filter_map(Phone::read).collect()
}

fn devicectl(arguments: &[&str]) -> Outcome<Command> {
    let mut command = tool::xcode_tool("devicectl")?;
    command.args(arguments);
    Ok(command)
}

/// Whether a command failed because the process it is for had already ended: `ESRCH`, which is 3.
fn found_no_process(output: &Output) -> bool {
    let code = |rest: &str| rest.trim_start_matches(|char: char| !char.is_ascii_digit()).split(|char: char| !char.is_ascii_digit()).next() == Some("3");
    !output.ok && output.stderr.split("NSPOSIXErrorDomain").skip(1).any(code)
}

fn failure(call: &Call, output: &Output) -> DriverFailure {
    DriverFailure::engine(format!("{}: {}", call.label(), output.complaint()))
}

/// Runs a command whose answer is JSON. Its options go first, since an app's arguments may follow the command's own.
fn json(command: &[&str], call: &Call) -> Outcome<Value> {
    let output = tool::run(devicectl(&["--quiet", "--json-output", "/dev/stdout"])?.args(command), call)?;
    if !output.ok {
        return Err(failure(call, &output));
    }
    serde_json::from_slice(&output.stdout).map_err(|error| DriverFailure::engine(format!("{}: devicectl's answer could not be read: {error}", call.label())))
}

pub fn list(call: &Call) -> Outcome<Vec<Phone>> {
    Ok(phones_in(&json(&["list", "devices"], call)?))
}

pub fn find(udid: &str, call: &Call) -> Outcome<Phone> {
    list(call)?.into_iter().find(|phone| phone.udid.eq_ignore_ascii_case(udid)).ok_or_else(|| {
        DriverFailure::invalid_config(format!("this Mac knows no iPhone or iPad {udid}"))
            .with_hint("connect it with a cable and trust this Mac; xcrun devicectl list devices shows what it knows")
    })
}

/// The phone's address inside CoreDevice's tunnel, which the question itself brings up.
pub fn tunnel_address(udid: &str, call: &Call) -> Outcome<IpAddr> {
    address_in(&json(&["device", "info", "details", "--device", udid], call)?).ok_or_else(|| {
        DriverFailure::engine(format!("{}: the device is on no cable, and CoreDevice has no tunnel to it", call.label()))
            .with_hint("connect it with a cable, or to this Mac's Wi-Fi, and unlock it")
            .retryable()
    })
}

fn address_in(details: &Value) -> Option<IpAddr> {
    match details {
        Value::Object(fields) => {
            fields.get("tunnelIPAddress").and_then(|address| address.as_str()?.parse().ok()).or_else(|| fields.values().find_map(address_in))
        }
        Value::Array(items) => items.iter().find_map(address_in),
        _ => None,
    }
}

pub fn is_locked(udid: &str, call: &Call) -> Outcome<bool> {
    let state = json(&["device", "info", "lockState", "--device", udid], call)?;
    state.pointer("/result/passcodeRequired").and_then(Value::as_bool).ok_or_else(|| DriverFailure::engine(format!("{}: the device did not say", call.label())))
}

pub struct Devicectl {
    pub udid: String,
}

impl Devicectl {
    fn attempt(&self, command: &[&str], call: &Call) -> Outcome<Output> {
        tool::act(devicectl(&["--quiet"])?.args(command).args(["--device", &self.udid]), call)
    }

    fn act(&self, command: &[&str], call: &Call) -> Outcome<()> {
        let output = self.attempt(command, call)?;
        if output.ok { Ok(()) } else { Err(failure(call, &output)) }
    }

    fn apps(&self, filter: &[&str], call: &Call) -> Outcome<Vec<App>> {
        let mut command = vec!["device", "info", "apps", "--device", &self.udid, "--include-all-apps"];
        command.extend(filter);
        Ok(apps_in(&json(&command, call)?))
    }

    fn app(&self, bundle_id: &str, call: &Call) -> Outcome<Option<App>> {
        Ok(self.apps(&["--bundle-id", bundle_id], call)?.into_iter().find(|app| app.info.bundle_id == bundle_id))
    }
}

struct App {
    info: InstalledAppInfo,
    /// The folder it is installed in, as a `file:` URL that its processes' executables start with.
    url: String,
}

fn apps_in(listed: &Value) -> Vec<App> {
    let read = |app: &Value| {
        let text = |key: &str| app[key].as_str().filter(|text| !text.is_empty()).map(str::to_owned);
        let system = !app["removable"].as_bool().unwrap_or(true) || app["builtByDeveloper"] == false && text("bundleIdentifier")?.starts_with("com.apple.");
        let info = InstalledAppInfo { bundle_id: text("bundleIdentifier")?, name: text("name"), version: text("version"), system };
        Some(App { info, url: text("url").unwrap_or_default() })
    };
    listed.pointer("/result/apps").and_then(Value::as_array).into_iter().flatten().filter_map(read).collect()
}

/// The processes that run from an app's folder, its extensions included. iOS names the folder with and without `/private`.
fn processes_of(running: &Value, app: &str) -> Vec<u64> {
    let plain = |url: &str| url.trim_start_matches("file://").trim_start_matches("/private").trim_end_matches('/').to_owned();
    let folder = format!("{}/", plain(app));
    let inside = |process: &Value| {
        let runs = process["executable"].as_str().is_some_and(|executable| plain(executable).starts_with(&folder));
        runs.then(|| process["processIdentifier"].as_u64()).flatten()
    };
    let found = running.pointer("/result/runningProcesses").and_then(Value::as_array).into_iter().flatten();
    if folder == "/" { Vec::new() } else { found.filter_map(inside).collect() }
}

/// The link an app is started with: it is the one the app reports as its first, which a link that comes once it runs is
/// not. Only an app that is ended first is sure to start.
fn first_link(params: &AppOpenParams) -> Option<&str> {
    params.url.as_deref().filter(|_| params.relaunch)
}

/// What follows `devicectl device process launch`.
fn launch_arguments(params: &AppOpenParams, bundle_id: &str) -> Outcome<Vec<String>> {
    let mut arguments = Vec::new();
    if params.relaunch {
        arguments.push("--terminate-existing".into());
    }
    if let Some(url) = first_link(params) {
        arguments.extend(["--payload-url".into(), url.into()]);
    }
    if !params.environment.is_empty() {
        let environment = serde_json::to_string(&params.environment).map_err(|error| DriverFailure::invalid_argument(error.to_string()))?;
        arguments.extend(["--environment-variables".into(), environment]);
    }
    arguments.push(bundle_id.into());
    if !params.arguments.is_empty() {
        // Without it, devicectl takes `-AppleLanguages` for an option of its own.
        arguments.push("--".into());
        arguments.extend_from_slice(&params.arguments);
    }
    Ok(arguments)
}

impl Host for Devicectl {
    fn launch(&self, params: &AppOpenParams, bundle_id: &str, call: &Call) -> Outcome<bool> {
        let mut command = devicectl(&["--quiet", "device", "process", "launch", "--device", &self.udid])?;
        let output = tool::act(command.args(launch_arguments(params, bundle_id)?), call)?;
        if output.ok {
            return Ok(first_link(params).is_some());
        }
        if self.app(bundle_id, call).map_err(DriverFailure::delivered)?.is_none() {
            return Err(not_installed(bundle_id, call));
        }
        Err(failure(call, &output).delivered())
    }

    fn terminate(&self, bundle_id: &str, call: &Call) -> Outcome<()> {
        let app = self.app(bundle_id, call)?.ok_or_else(|| not_installed(bundle_id, call))?;
        let running = json(&["device", "info", "processes", "--device", &self.udid], call)?;
        for (count, pid) in processes_of(&running, &app.url).into_iter().enumerate() {
            let ended = self.attempt(&["device", "process", "terminate", "--kill", "--pid", &pid.to_string()], call);
            // iOS ends an app's extensions by itself soon after the app.
            let ended = ended.and_then(|output| if output.ok || found_no_process(&output) { Ok(()) } else { Err(failure(call, &output)) });
            ended.map_err(|failure| if count > 0 { failure.delivered() } else { failure })?;
        }
        Ok(())
    }

    fn install(&self, params: &AppInstallParams, call: &Call) -> Outcome<InstalledAppInfo> {
        let app = inspect(&params.path, call)?;
        let old = params.bundle_id.as_deref().unwrap_or(&app.bundle_id);
        tool::reinstall(|| Ok(params.reinstall && self.uninstall(old, call)?), || self.act(&["device", "install", "app", &params.path], call))?;
        Ok(app)
    }

    fn uninstall(&self, bundle_id: &str, call: &Call) -> Outcome<bool> {
        if self.app(bundle_id, call)?.is_none() {
            return Ok(false);
        }
        self.act(&["device", "uninstall", "app", bundle_id], call)?;
        Ok(true)
    }

    fn list_apps(&self, call: &Call) -> Outcome<Vec<InstalledAppInfo>> {
        Ok(self.apps(&[], call)?.into_iter().map(|app| app.info).collect())
    }

    fn is_locked(&self, call: &Call) -> Outcome<bool> {
        is_locked(&self.udid, call)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn legacy(udid: &str, platform: &str, state: &str, developer_mode: &str) -> Value {
        json!({
            "identifier": "11111111-2222-4333-8444-555555555555",
            "hardwareProperties": { "platform": platform, "udid": udid, "marketingName": "iPhone 16", "reality": "physical" },
            "deviceProperties": { "name": "Old phone", "osVersionNumber": "18.5", "developerModeStatus": developer_mode, "ddiServicesAvailable": true },
            "connectionProperties": { "pairingState": "paired", "tunnelState": state },
        })
    }

    #[test]
    fn a_phone_is_read_from_the_fields_xcode_26_has() {
        let phones = phones_in(&json!({ "result": { "devices": [
            legacy("00008140-0000000000000001", "iOS", "disconnected", "enabled"),
            legacy("00008140-0000000000000002", "watchOS", "connected", "enabled"),
        ] } }));
        assert_eq!(phones.len(), 1);
        let info = phones[0].info();
        assert_eq!((info.id.as_str(), info.name.as_str(), info.os_version.as_deref()), ("00008140-0000000000000001", "Old phone", Some("18.5")));
        // A phone on a cable has no tunnel until something asks for one.
        assert!(info.booted && phones[0].obstacle().is_none() && phones[0].developer_services == Some(true));
    }

    #[test]
    fn a_phone_is_read_from_the_fields_xcode_27_has_and_a_simulator_is_left_out() {
        let device = |udid: &str, reality: &str| {
            json!({ "properties": {
                "hardware": { "platform": "iOS", "udid": udid, "marketingName": "iPhone 18 Pro", "reality": reality },
                "software": { "osVersionNumber": { "stringValue": "27.0.1" } },
                "connection": { "pairingState": "paired", "state": "unavailable" },
                "state": { "name": "New phone", "developerModeStatus": { "enabled": { "mode": 1 } } },
            } })
        };
        let phones = phones_in(
            &json!({ "result": { "devices": [device("AAAAAAAA-0000-4000-8000-000000000000", "simulated"), device("00008150-0000000000000003", "physical")] } }),
        );
        let [phone] = phones.as_slice() else { panic!("{phones:?}") };
        assert_eq!((phone.udid.as_str(), phone.model.as_str(), phone.os_version.as_deref()), ("00008150-0000000000000003", "iPhone 18 Pro", Some("27.0.1")));
        assert_eq!((phone.developer_mode, phone.reachable()), (Some(true), false));
        assert_eq!(phone.obstacle().unwrap().message, "New phone is not connected");
    }

    #[test]
    fn a_phone_says_what_stops_a_session_on_it() {
        let off = Phone::read(&legacy("A", "iOS", "connected", "disabled")).unwrap();
        assert!(off.obstacle().unwrap().message.contains("Developer Mode is off"));
        let stranger = Phone { paired: false, ..off };
        assert!(stranger.obstacle().unwrap().message.contains("not paired"));
    }

    #[test]
    fn an_apps_arguments_are_kept_apart_from_devicectls() {
        let words = |list: &[&str]| list.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
        let params = AppOpenParams {
            bundle_id: None,
            url: None,
            relaunch: true,
            arguments: words(&["-AppleLanguages", "(en)", "--console"]),
            environment: Default::default(),
        };
        assert_eq!(
            launch_arguments(&params, "com.example.shop").unwrap(),
            words(&["--terminate-existing", "com.example.shop", "--", "-AppleLanguages", "(en)", "--console"])
        );
    }

    #[test]
    fn an_app_that_is_started_anew_gets_its_link_at_launch_and_one_that_may_run_does_not() {
        let words = |list: &[&str]| list.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
        let link = |relaunch| AppOpenParams {
            bundle_id: None,
            url: Some("shop://orders/42?ref=cold".into()),
            relaunch,
            arguments: Vec::new(),
            environment: Default::default(),
        };
        assert_eq!(
            launch_arguments(&link(true), "com.example.shop").unwrap(),
            words(&["--terminate-existing", "--payload-url", "shop://orders/42?ref=cold", "com.example.shop"])
        );
        assert_eq!(first_link(&link(true)), Some("shop://orders/42?ref=cold"));
        // devicectl only brings an app that runs to the front, and may then drop the link.
        assert_eq!(launch_arguments(&link(false), "com.example.shop").unwrap(), words(&["com.example.shop"]));
        assert_eq!(first_link(&link(false)), None);
    }

    #[test]
    fn the_tunnel_address_is_found_wherever_the_details_put_it() {
        let details = json!({ "result": { "connectionProperties": { "tunnelIPAddress": "fd4c:98be:21f7::1" } } });
        assert_eq!(address_in(&details), "fd4c:98be:21f7::1".parse().ok());
        assert_eq!(address_in(&json!({ "result": {} })), None);
    }

    #[test]
    fn a_process_that_ended_by_itself_is_told_from_one_that_could_not_be_ended() {
        let found_none = |ok: bool, stderr: &str| found_no_process(&Output { ok, stdout: Vec::new(), stderr: stderr.into() });
        let failed = |reason: &str| format!("ERROR: The process could not be ended. (com.apple.dt.CoreDeviceError error 10003 (0x2713))\n{reason}\n");
        assert!(found_none(false, &failed("       The operation couldn\u{2019}t be completed. No such process (NSPOSIXErrorDomain error 3 (0x3))")));
        for reason in ["Operation not permitted (NSPOSIXErrorDomain error 1 (0x1))", "Input/output error (NSPOSIXErrorDomain error 35 (0x23))", "pid 3"] {
            assert!(!found_none(false, &failed(reason)), "{reason}");
        }
    }

    #[test]
    fn an_app_is_ended_by_the_processes_in_its_folder() {
        let apps = apps_in(&json!({ "result": { "apps": [
            { "bundleIdentifier": "com.example.shop", "name": "Shop", "version": "1.2", "removable": true, "builtByDeveloper": true,
              "url": "file:///private/var/containers/Bundle/Application/1A/Shop.app/" },
            { "bundleIdentifier": "com.apple.Preferences", "name": "Settings", "version": "1.0", "removable": false, "builtByDeveloper": false, "url": "file:///Applications/Preferences.app/" },
        ] } }));
        assert_eq!(apps.iter().map(|app| app.info.system).collect::<Vec<_>>(), [false, true]);
        let running = json!({ "result": { "runningProcesses": [
            { "processIdentifier": 10, "executable": "file:///private/var/containers/Bundle/Application/1A/Shop.app/Shop" },
            { "processIdentifier": 11, "executable": "file:///var/containers/Bundle/Application/1A/Shop.app/PlugIns/Share.appex/Share" },
            { "processIdentifier": 12, "executable": "file:///private/var/containers/Bundle/Application/1A/Shop.app.old/Shop" },
            { "processIdentifier": 13 },
        ] } });
        assert_eq!(processes_of(&running, &apps[0].url), [10, 11]);
        assert!(processes_of(&running, "").is_empty());
    }
}
