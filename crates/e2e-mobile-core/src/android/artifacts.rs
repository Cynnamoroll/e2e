//! The server that runs on the device, built by `android-server/build.ts` and kept in this library, so a machine that only
//! drives devices needs no Android SDK.

/// Runs under `app_process`, with nothing installed.
pub const DEX: &[u8] = include_bytes!("../../android-server/prebuilt/e2e-android.dex");

/// The same code for `am instrument`.
pub const APK: &[u8] = include_bytes!("../../android-server/prebuilt/e2e-android.apk");

pub const PACKAGE: &str = "dev.e2e.android";
pub const MAIN_CLASS: &str = "dev.e2e.android.AppProcessMain";
pub const INSTRUMENTATION: &str = "dev.e2e.android/.EngineInstrumentation";

/// The hash of the sources both were built from.
pub fn stamp() -> &'static str {
    include_str!("../../android-server/prebuilt/sources.txt").trim_ascii()
}

/// The version code `build.ts` gave the APK: the low 30 bits of the stamp, plus one.
pub fn version_code() -> u32 {
    let stamp = u64::from_str_radix(stamp(), 16).unwrap_or_default();
    (stamp & 0x3fff_ffff) as u32 + 1
}

/// Named after its content, so a session never starts a server of another version.
pub fn dex_path() -> String {
    format!("/data/local/tmp/e2e-android-{}.dex", stamp())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// FNV-1a over the manifest and the Java files, as `build.ts` computes it.
    #[test]
    fn the_prebuilt_server_was_built_from_these_sources() {
        let server = Path::new(env!("CARGO_MANIFEST_DIR")).join("android-server");
        let mut java: Vec<_> = std::fs::read_dir(server.join("java/dev/e2e/android")).unwrap().map(|entry| entry.unwrap().path()).collect();
        java.sort();
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for source in std::iter::once(server.join("AndroidManifest.xml")).chain(java) {
            // A Windows checkout may carry CRLF.
            for byte in std::fs::read_to_string(source).unwrap().replace("\r\n", "\n").bytes() {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(format!("{hash:016x}"), super::stamp(), "run `node crates/e2e-mobile-core/android-server/build.ts`");
    }

    /// `WindowManagerGlobal` holds the window manager for an app. From Android 17 on its first look also reads memory that
    /// only a process started as an app is handed, and throws under `app_process`.
    #[test]
    fn the_server_asks_the_service_manager_for_the_window_manager() {
        let java = Path::new(env!("CARGO_MANIFEST_DIR")).join("android-server/java/dev/e2e/android");
        for source in std::fs::read_dir(java).unwrap().map(|entry| entry.unwrap().path()) {
            let asks = std::fs::read_to_string(&source).unwrap().contains("getWindowManagerService");
            assert!(!asks, "{} asks WindowManagerGlobal for it", source.display());
        }
    }
}
