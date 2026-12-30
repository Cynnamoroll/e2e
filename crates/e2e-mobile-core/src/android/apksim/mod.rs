//! Google's droidsim, which the Android CLI runs as `apksim`: one APK as a process of this machine, with no emulator.
//!
//! `socket` speaks to a running engine, `cli` starts one and installs apps, and `instance` is what an engine keeps on disk.
//! An engine this driver starts runs its own server in the app, as `hosting` prepares it, and `server` asks that what
//! accessibility says of the screen. An engine that somebody else started has no server: there `tree` turns the engine's views
//! into the tree of a device, so `super::tree` means the same for both, and `secrets` keeps back what a password field shows,
//! which the engine hands out as it is. `launch`, `input`, and `session` are the operations.
//!
//! An app here runs as the user, with nothing between it and the user's files. So an instance is listed and never chosen:
//! a session names it.

#[cfg(unix)]
mod cli;
#[cfg(unix)]
mod doctor;
#[cfg(unix)]
mod hosting;
#[cfg(unix)]
mod input;
#[cfg(unix)]
mod instance;
#[cfg(unix)]
mod launch;
#[cfg(unix)]
mod libs;
#[cfg(unix)]
mod secrets;
#[cfg(unix)]
mod server;
#[cfg(unix)]
mod session;
#[cfg(unix)]
mod socket;
#[cfg(unix)]
mod tree;

use crate::call::Call;
use crate::driver::{Claim, MobileBackend, OpenedSession};
use crate::types::*;

const PREFIX: &str = "apksim:";

/// The instance a device id names, when it is one of this backend.
pub fn instance_of(device_id: &str) -> Option<&str> {
    device_id.strip_prefix(PREFIX)
}

pub fn id_of(instance: &str) -> String {
    format!("{PREFIX}{instance}")
}

#[derive(Default)]
pub struct Apksim {}

/// The name in a device id, refused when no instance can have it.
#[cfg(unix)]
fn named<'a>(device_id: &'a str, call: &Call) -> Outcome<&'a str> {
    let name = instance_of(device_id).unwrap_or_default();
    if instance::is_name(name) {
        return Ok(name);
    }
    Err(DriverFailure::invalid_config(format!("{}: \"{device_id}\" names no apksim instance", call.label()))
        .with_hint("write apksim:<instance>, with letters, digits, `_`, `-`, and `.` in the name and at least one that is not a digit"))
}

#[cfg(unix)]
fn info(name: &str, booted: bool) -> DeviceInfo {
    DeviceInfo {
        id: id_of(name),
        // A bare name is easily an emulator's too.
        name: id_of(name),
        platform: Platform::Android,
        kind: DeviceKind::Simulator,
        backend: DeviceBackend::Apksim,
        os_version: None,
        booted,
    }
}

#[cfg(unix)]
impl MobileBackend for Apksim {
    /// Asks the sockets of the instances on disk. The CLI is never run for this: it creates the instance it is asked about.
    fn list_devices(&self, call: &Call) -> Outcome<DeviceList> {
        let instances = instance::Instances::of_user()?.found(call)?;
        call.check()?;
        Ok(instances.into_iter().map(|(name, runs)| info(&name, runs)).collect::<Vec<_>>().into())
    }

    /// Nothing boots before an app does, so this only finds out whether one could.
    fn boot(&self, device_id: &str, call: &Call) -> Outcome<DeviceInfo> {
        let name = named(device_id, call)?;
        let instance = instance::Instances::of_user()?.instance(name, call)?;
        cli::Cli::find(call)?;
        Ok(info(name, instance.control().answers(call)?))
    }

    fn open(&self, config: &DeviceSessionConfig, _: &Claim, call: &Call) -> Outcome<OpenedSession> {
        let name = named(&config.device_id, call)?;
        let instance = instance::Instances::of_user()?.instance(name, call)?;
        let session = session::ApksimSession::open(instance, config.coordinates.unwrap_or(AndroidCoordinates::Dp), call)?;
        let (unit, scale) = session.measures();
        Ok(OpenedSession { device: info(name, true), unit, scale, session: Box::new(session) })
    }

    fn doctor(&self, device_id: Option<&str>, call: &Call) -> Outcome<Vec<DoctorCheck>> {
        doctor::examine(device_id, call)
    }
}

/// Google ships droidsim for macOS and Linux, and its socket is a Unix one.
#[cfg(not(unix))]
impl MobileBackend for Apksim {
    fn list_devices(&self, _: &Call) -> Outcome<DeviceList> {
        Ok(Vec::new().into())
    }

    fn boot(&self, device_id: &str, call: &Call) -> Outcome<DeviceInfo> {
        Err(not_here(device_id, call))
    }

    fn open(&self, config: &DeviceSessionConfig, _: &Claim, call: &Call) -> Outcome<OpenedSession> {
        Err(not_here(&config.device_id, call))
    }

    fn doctor(&self, device_id: Option<&str>, call: &Call) -> Outcome<Vec<DoctorCheck>> {
        device_id.map_or_else(|| Ok(Vec::new()), |id| Err(not_here(id, call)))
    }
}

#[cfg(not(unix))]
fn not_here(device_id: &str, call: &Call) -> DriverFailure {
    DriverFailure::unsupported(format!("{}: {device_id} needs apksim, which runs on macOS and Linux only", call.label()))
        .with_hint("name an emulator or a connected phone")
}

#[cfg(all(test, unix))]
mod tests;
