// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Copyright (c) 2026 Rayek

//! Install, check and remove the official lsfg-vk build in ~/.local.
//!
//! DeckyLS never ships or changes lsfg-vk (CC BY-NC-ND 4.0): it downloads the author's unmodified release archive
//! from builds.lsfg-vk.dev, checks it against the hash pinned here and unpacks it the way the author's install guide
//! does (`tar -xf ... -C ~/.local`). The files it wrote are recorded so that removal deletes exactly those.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use dk::fs::{
    Content, Json, Status, WriteOptions, load_json, remove_json, write_atomic, write_json,
};
use dk::{Error, json};
use serde::Serialize;
use serde_json::{Map, Value};

pub const LSFG_VERSION: &str = "2.1.0";
const URL: &str = "https://builds.lsfg-vk.dev/lsfg-vk-2.1.0.tar.xz";
/// The download and any redirect stay on the author's build server.
const HOSTS: &[&str] = &["builds.lsfg-vk.dev"];
const SHA256: &str = "b406baedd07fe75ef63afea49bf884346a0c85cde3ccd87fedc5da5a91f19cba";
/// Every file of the lsfg-vk releases DeckyLS has installed.
const FILES: &[&str] = &[
    "bin/lsfg-vk-cli",
    "bin/lsfg-vk-ui",
    "lib/liblsfg-vk-layer.so",
    "lib/liblsfg-vk-layer.x86.so",
    "share/applications/gay.pancake.lsfg-vk-ui.desktop",
    "share/icons/hicolor/256x256/apps/gay.pancake.lsfg-vk-ui.png",
    "share/vulkan/implicit_layer.d/VkLayer_LSFGVK_frame_generation.json",
    "share/vulkan/implicit_layer.d/VkLayer_LSFGVK_frame_generation.x86.json",
];
/// The programs that tell one of those releases from any other lsfg-vk: (version, file, SHA-256). A new pinned version
/// adds its own and keeps these.
pub const RELEASES: &[(&str, &str, &str)] = &[
    (
        "2.0.0",
        "bin/lsfg-vk-cli",
        "1049e406777656c28b27206aa9916699bcfb8bcd0a9e5e6e37ca2204d41d3940",
    ),
    (
        "2.0.0",
        "lib/liblsfg-vk-layer.so",
        "f629a74b2080a7db34e0d505507c4f7ca9b392aa6232e94bc82b9ffbf3e29d61",
    ),
    (
        "2.0.0",
        "lib/liblsfg-vk-layer.x86.so",
        "d68ed588ded3a027e20c5e5d8beb16a2b3e3cbe1d82961aebffaeb5abe176414",
    ),
    (
        "2.1.0",
        "bin/lsfg-vk-cli",
        "7779313fac092b025bc7f2dd4ec7f3996c3164c94ad2cb4d82048697a8235ec6",
    ),
    (
        "2.1.0",
        "lib/liblsfg-vk-layer.so",
        "b34f1a13609e359afb5752a60f283b62ac9c599dae0bb34b04d166c06021b35f",
    ),
    (
        "2.1.0",
        "lib/liblsfg-vk-layer.x86.so",
        "2c43c588792c74add25df44e1ebb98e9577ec5860223d2a35d6e2b9749feee17",
    ),
];
/// The 2.1.0 archive is 0.6 MiB.
const MAX_DOWNLOAD: usize = 16 * 1024 * 1024;
/// What the archive may unpack to, in all (its files are about 7 MiB).
const MAX_UNPACKED: u64 = 256 * 1024 * 1024;
const TOP_DIRS: &[&str] = &["bin", "lib", "share"];
const HEALTHY: &str = "did not find any issues";
/// The error for a download or archive that is not installed; its text is for the panel.
pub const INSTALL_ERROR: &str = "Install";

pub fn install_error(message: impl Into<String>) -> Error {
    Error::new(INSTALL_ERROR, message)
}

/// The pinned archive from builds.lsfg-vk.dev, checked against its SHA-256.
pub async fn download() -> Result<Vec<u8>, Error> {
    let options = dk::net::Options {
        limit: MAX_DOWNLOAD,
        ..dk::net::Options::hosts(HOSTS)
    };
    dk::net::get(URL, Some(SHA256), &options)
        .await
        .map_err(|e| match e.kind {
            dk::net::TOO_LARGE => install_error(
                "The lsfg-vk download is larger than expected; nothing was installed.",
            ),
            dk::net::MISMATCH => install_error(
                "The lsfg-vk download does not match the expected release; nothing was installed.",
            ),
            _ => install_error(format!(
                "Could not download lsfg-vk from builds.lsfg-vk.dev: {e}"
            )),
        })
}

/// The path without the parts that lead nowhere: `./a//b/../c` is `a/c`. A `..` that climbs out stays in front.
fn normpath(path: &str) -> String {
    if path.is_empty() {
        return ".".into();
    }
    let lead = match (
        path.starts_with("//"),
        path.starts_with("///"),
        path.starts_with('/'),
    ) {
        (true, false, _) => "//",
        (_, _, true) => "/",
        _ => "",
    };
    let mut parts: Vec<&str> = vec![];
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if lead.is_empty() && parts.last().is_none_or(|p| *p == "..") => parts.push(".."),
            ".." if !parts.is_empty() => {
                parts.pop();
            }
            ".." => {}
            part => parts.push(part),
        }
    }
    let joined = format!("{lead}{}", parts.join("/"));
    if joined.is_empty() {
        ".".into()
    } else {
        joined
    }
}

/// A file of the archive: its path under the prefix, content and mode.
pub type Planned = (PathBuf, Vec<u8>, u32);

/// (relative path, content, mode) for every file, refusing anything that could land outside its prefix.
fn members(archive: &[u8]) -> Result<Vec<(String, Vec<u8>, u32)>, Error> {
    let unreadable = |e: &dyn std::fmt::Display| {
        install_error(format!("The lsfg-vk archive cannot be read: {e}"))
    };
    let mut tar_bytes = vec![];
    lzma_rust2::XzReader::new(archive, false)
        .take(MAX_UNPACKED)
        .read_to_end(&mut tar_bytes)
        .map_err(|e| unreadable(&e))?;
    let mut tar = tar::Archive::new(tar_bytes.as_slice());
    let mut files = vec![];
    for entry in tar.entries().map_err(|e| unreadable(&e))? {
        let mut entry = entry.map_err(|e| unreadable(&e))?;
        let raw = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let kind = entry.header().entry_type();
        // a refusal names a folder without its trailing slashes
        let raw = if kind.is_dir() {
            raw.trim_end_matches('/').to_owned()
        } else {
            raw
        };
        let name = normpath(&raw);
        if name == "." {
            continue;
        }
        if raw.starts_with('/')
            || name.starts_with("..")
            || !TOP_DIRS.contains(&name.split('/').next().unwrap_or(""))
        {
            return Err(install_error(format!(
                "Unexpected path in the lsfg-vk archive: {raw}"
            )));
        }
        if kind.is_dir() {
            continue;
        }
        if !(kind.is_file() || kind.is_contiguous() || kind.is_gnu_sparse()) {
            return Err(install_error(format!(
                "Unexpected entry type in the lsfg-vk archive: {raw}"
            )));
        }
        let mode = entry.header().mode().map_err(|e| unreadable(&e))?;
        let mut content = vec![];
        entry
            .read_to_end(&mut content)
            .map_err(|e| unreadable(&e))?;
        files.push((name, content, mode));
    }
    if files.is_empty() {
        return Err(install_error("The lsfg-vk archive is empty."));
    }
    Ok(files)
}

/// Every file of the archive under prefix (~/.local), all checked before anything is written.
pub fn plan(archive: &[u8], prefix: &Path) -> Result<Vec<Planned>, Error> {
    Ok(members(archive)?
        .into_iter()
        .map(|(name, content, mode)| {
            (
                name.split('/')
                    .fold(prefix.to_owned(), |p, part| p.join(part)),
                content,
                mode,
            )
        })
        .collect())
}

/// Write the planned files; returns their paths.
pub fn install(files: &[Planned]) -> Result<Vec<PathBuf>, Error> {
    for (dest, content, mode) in files {
        let mode = match mode & 0o755 {
            0 => 0o644, // the archive says nothing
            mode => mode,
        };
        let options = WriteOptions {
            mode: Some(mode),
            ..Default::default()
        };
        write_atomic(dest, Content::Bytes(content), &options)?;
    }
    Ok(files.iter().map(|(dest, _, _)| dest.clone()).collect())
}

/// Delete the recorded files; folders such as ~/.local/bin stay, other software uses them. Returns
/// (path, reason) for the files that could not be deleted.
pub fn uninstall(files: &[String]) -> Vec<(String, String)> {
    let mut failed: Vec<(String, String)> = vec![];
    for path in files {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {} // already gone, which is what removing it was for
            Err(e) => {
                let reason = Error::from(e).shown();
                match failed.iter_mut().find(|(p, _)| p == path) {
                    Some(known) => known.1 = reason,
                    None => failed.push((path.clone(), reason)),
                }
            }
        }
    }
    failed
}

/// The release of DeckyLS's own that is in prefix (~/.local), whatever the list says: its version and the files
/// there, or None for any other lsfg-vk. One of its programs is enough, so a damaged installation is found too; its
/// version is "" then, as for one cut short between two releases.
pub fn find_release(
    prefix: &Path,
    releases: &[(&'static str, &str, &str)],
) -> Option<(&'static str, Vec<String>)> {
    let path = |name: &str| name.split('/').fold(prefix.to_owned(), |p, n| p.join(n));
    let mut hashes = BTreeMap::new(); // 7 MB in all, read once
    for (_, name, _) in releases {
        hashes.entry(*name).or_insert_with(|| {
            let data = std::fs::read(path(name)).ok()?;
            Some(dk::fs::sha256(&data))
        });
    }
    let is_there = |r: &(&str, &str, &str)| hashes[r.1].as_deref() == Some(r.2);
    if !releases.iter().any(is_there) {
        return None;
    }
    let whole = |version: &&str| releases.iter().all(|r| r.0 != *version || is_there(r));
    let version = releases.iter().map(|r| r.0).find(whole).unwrap_or_default();
    let files = FILES.iter().map(|name| path(name)).filter(|p| p.exists());
    let files = files.map(|p| p.to_string_lossy().into_owned()).collect();
    Some((version, files))
}

/// The files are what the list is for: with one of them unreadable the last good copy knows more than the rest.
fn valid_manifest(data: &Value) -> Result<(), String> {
    let files = data["files"].as_array();
    match files.is_some_and(|f| f.iter().all(Value::is_string)) {
        true => Ok(()),
        false => Err("not a list of installed files".into()),
    }
}

/// What DeckyLS installed: `{"version": ..., "files": [...]}`, kept in the plugin's settings folder.
pub struct Manifest {
    path: PathBuf,
    /// Why the list could not be read; the panel shows it.
    pub problem: String,
    pub version: String,
    pub files: Vec<String>,
    /// The whole object as read, for the keys a newer version may have added.
    data: Map<String, Value>,
}

impl Manifest {
    /// Whether a file of the Vulkan layer DeckyLS installed was deleted: games get no frame generation then.
    pub fn layer_gone(&self) -> bool {
        let is_layer = |path: &Path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            name.starts_with("liblsfg-vk-layer") || name.starts_with("VkLayer_LSFGVK")
        };
        self.files
            .iter()
            .map(Path::new)
            .any(|path| is_layer(path) && !path.exists())
    }

    pub fn open(path: PathBuf) -> Self {
        let options = Json {
            validate: Some(&valid_manifest),
            ..Default::default()
        };
        let (value, problem) = match load_json(&path, Value::Null, &options) {
            Ok(loaded) if loaded.status == Status::Lost => (Value::Null, Some(loaded.detail)),
            Ok(loaded) => (loaded.value, None),
            // unreadable for now (permissions, I/O): nothing is touched, nothing is assumed
            Err(e) => (Value::Null, Some(e.shown())),
        };
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let files = value["files"]
            .as_array()
            .map(|f| f.iter().map(text).collect())
            .unwrap_or_default();
        Self {
            path,
            problem: problem
                .map(|d| format!("DeckyLS's list of installed lsfg-vk files cannot be read ({d})."))
                .unwrap_or_default(),
            version: text(&value["version"]),
            files,
            data: value.as_object().cloned().unwrap_or_default(),
        }
    }

    pub fn save(&mut self, version: &str, files: Vec<String>) -> Result<(), Error> {
        let mut data = self.data.clone();
        data.insert("version".into(), json!(version));
        data.insert("files".into(), json!(files));
        write_json(&self.path, &Value::Object(data.clone()), &Json::default())?;
        (self.version, self.files, self.data) = (version.to_owned(), files, data);
        Ok(())
    }

    pub fn clear(&mut self) -> Result<(), Error> {
        remove_json(&self.path, false)?;
        (self.version, self.files, self.data) = (String::new(), vec![], Map::new());
        Ok(())
    }
}

#[cfg(unix)]
fn executable(path: &Path) -> bool {
    nix::unistd::access(path, nix::unistd::AccessFlags::X_OK).is_ok()
}

#[cfg(not(unix))]
fn executable(path: &Path) -> bool {
    path.exists()
}

/// The first file called `name` on PATH that this user may run.
fn which(name: &str) -> Option<String> {
    let path = std::env::var("PATH").unwrap_or_else(|_| "/bin:/usr/bin".into());
    path.split(':').find_map(|dir| {
        let found = match dir {
            "" => name.to_owned(),
            dir if dir.ends_with('/') => format!("{dir}{name}"),
            dir => format!("{dir}/{name}"),
        };
        let p = Path::new(&found);
        (p.exists() && executable(p) && !p.is_dir()).then_some(found)
    })
}

/// lsfg-vk-cli in ~/.local/bin, else on PATH; "" when lsfg-vk is not installed.
pub fn find_cli(home: &Path) -> String {
    let local = home.join(".local").join("bin").join("lsfg-vk-cli");
    if executable(&local) {
        return local.to_string_lossy().into_owned();
    }
    which("lsfg-vk-cli").unwrap_or_default()
}

/// Whether lsfg-vk of this version takes the profile keys 2.1 added; `None` when it is no version, such as "(unknown)".
pub fn has_new_keys(version: &str) -> Option<bool> {
    let mut parts = version.split('.').map(|part| part.parse::<u32>().ok());
    Some((parts.next()??, parts.next()??) >= (2, 1))
}

/// lsfg-vk's own verdict on the installation.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Verdict {
    pub ok: bool,
    pub text: String,
    /// The version of the installed layer, "" when lsfg-vk did not say.
    pub version: String,
}

/// Asks lsfg-vk about the installation; `None` when it is not installed.
pub async fn healthcheck(cli: &str) -> Option<Verdict> {
    if cli.is_empty() {
        return None;
    }
    let failed = |text: String| {
        Some(Verdict {
            ok: false,
            text,
            version: String::new(),
        })
    };
    let output = dk::process::run(
        &[cli, "healthcheck"],
        Duration::from_secs(20),
        Default::default(),
    )
    .await;
    let output = match output {
        Ok(output) => output,
        // its text has the program's full path, with the user's name in it
        Err(e) if e.name() == dk::process::TIMED_OUT => {
            return failed("lsfg-vk-cli did not answer within 20 s.".into());
        }
        Err(e) => return failed(format!("lsfg-vk-cli could not run: {}", e.shown())),
    };
    let text = output.stdout_text() + &output.stderr_text();
    let text = text.trim();
    let said = |program: &str| {
        let line = format!("Installed {program} version:");
        let rest = text.lines().filter_map(|l| l.strip_prefix(&line));
        rest.map(str::trim).rfind(|v| has_new_keys(v).is_some())
    };
    // without Lossless Scaling's DLL, 2.1.0 has its error message in the layer's line
    let version = said("lsfg-vk-layer").or_else(|| said("lsfg-vk-cli"));
    Some(Verdict {
        ok: output.returncode == 0 && text.contains(HEALTHY),
        text: text.to_owned(),
        version: version.unwrap_or_default().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use proptest::collection::vec;
    use proptest::prelude::*;
    use proptest::sample::{Index, select};

    use super::*;
    use crate::service::tests::TempDir;

    /// An xz tar of these entries: (name, type flag, content).
    fn archive(entries: &[(&str, u8, &[u8])]) -> Vec<u8> {
        let mut builder = tar::Builder::new(vec![]);
        for (name, kind, content) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::new(*kind));
            header.set_size(content.len() as u64);
            header.set_mode(if *kind == b'5' { 0o755 } else { 0o777 });
            let bytes = header.as_mut_bytes();
            bytes[..100].fill(0);
            bytes[..name.len()].copy_from_slice(name.as_bytes());
            header.set_cksum();
            builder.append(&header, *content).unwrap();
        }
        xz(&builder.into_inner().unwrap())
    }

    fn xz(data: &[u8]) -> Vec<u8> {
        let mut out = vec![];
        let options = lzma_rust2::XzOptions::with_preset(0); // the fastest
        let mut writer = lzma_rust2::XzWriter::new(&mut out, options).unwrap();
        std::io::Write::write_all(&mut writer, data).unwrap();
        writer.finish().unwrap();
        out
    }

    #[test]
    fn paths_are_normalised() {
        assert_eq!(normpath("./bin/x"), "bin/x");
        assert_eq!(normpath("bin//../lib/./y/"), "lib/y");
        assert_eq!(normpath("../x"), "../x");
        assert_eq!(normpath("/../x"), "/x");
        assert_eq!(normpath("//x"), "//x");
        assert_eq!(normpath("."), ".");
    }

    #[test]
    fn only_files_under_bin_lib_share_are_planned() {
        let prefix = Path::new("/home/deck/.local");
        let good = archive(&[
            ("./", b'5', b""),
            ("bin/", b'5', b""),
            ("bin/lsfg-vk-cli", b'0', b"x"),
        ]);
        assert_eq!(
            plan(&good, prefix).unwrap(),
            vec![(prefix.join("bin").join("lsfg-vk-cli"), b"x".to_vec(), 0o777)]
        );
        let message = |entries: &[(&str, u8, &[u8])]| {
            plan(&archive(entries), prefix)
                .unwrap_err()
                .message()
                .to_owned()
        };
        assert_eq!(
            message(&[("etc/x", b'0', b"")]),
            "Unexpected path in the lsfg-vk archive: etc/x"
        );
        assert_eq!(
            message(&[("bin/../../x", b'0', b"")]),
            "Unexpected path in the lsfg-vk archive: bin/../../x"
        );
        assert_eq!(
            message(&[("/bin/x", b'0', b"")]),
            "Unexpected path in the lsfg-vk archive: /bin/x"
        );
        assert_eq!(
            message(&[("lib/l", b'2', b"")]),
            "Unexpected entry type in the lsfg-vk archive: lib/l"
        );
        assert_eq!(
            message(&[("share/", b'5', b"")]),
            "The lsfg-vk archive is empty."
        );
        assert!(
            plan(b"not xz", prefix)
                .unwrap_err()
                .message()
                .starts_with("The lsfg-vk archive cannot be read: ")
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_health_check_believes_only_a_good_answer() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new();
        let cli = dir.join("lsfg-vk-cli");
        let check = |script: &str| {
            std::fs::write(&cli, script).unwrap();
            std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(healthcheck(cli.to_str().unwrap())).unwrap()
        };
        let version = "echo 'Installed lsfg-vk-layer version: 2.0.0'";
        let good = check(&format!("#!/bin/sh\n{version}\necho 'We {HEALTHY}.'\n"));
        assert_eq!((good.ok, good.version.as_str()), (true, "2.0.0"));
        // what 2.1.0 says without Lossless Scaling's DLL
        let error = "(lsfg-vk) [ERROR]: Failed to initialize lsfg-vk:\n(lsfg-vk) [ERROR]: - Unable to locate \
                     lsfg-vk.dll. Please check your configuration.\n(unknown)";
        let version = format!("echo 'Installed lsfg-vk-layer version: {error}'");
        let no_dll = check(&format!("#!/bin/sh\n{version}\necho 'We {HEALTHY}.'\n"));
        assert_eq!((no_dll.ok, no_dll.version.as_str()), (true, ""));
        let cli = "echo 'Installed lsfg-vk-cli version:   2.1.0'";
        let no_dll = check(&format!(
            "#!/bin/sh\n{cli}\n{version}\necho 'We {HEALTHY}.'\n"
        ));
        assert_eq!((no_dll.ok, no_dll.version.as_str()), (true, "2.1.0"));
        let failed = check(&format!("#!/bin/sh\necho '{HEALTHY}'\nexit 1\n"));
        assert!(!failed.ok);
        let problem = check("#!/bin/sh\necho 'Layer missing' >&2\n");
        assert_eq!(
            (problem.ok, problem.text.as_str()),
            (false, "Layer missing")
        );
        let text = check("#!/no/such/shell\n").text;
        assert!(text.starts_with("lsfg-vk-cli could not run: "), "{text}");
        assert!(!text.contains(&*dir.0.to_string_lossy()), "{text}");
    }

    #[test]
    fn only_a_version_says_whether_the_new_keys_are_taken() {
        for (version, new) in [
            ("2.0.0", Some(false)),
            ("2.0.0.r11", Some(false)),
            ("1.9", Some(false)),
            ("2.1.0", Some(true)),
            ("2.10", Some(true)),
            ("3.0.0-rc1", Some(true)),
            ("(unknown)", None),
            ("(lsfg-vk) [ERROR]: Failed to initialize lsfg-vk:", None),
            ("2", None),
            ("", None),
        ] {
            assert_eq!(has_new_keys(version), new, "{version}");
        }
        assert_eq!(has_new_keys(LSFG_VERSION), Some(true));
    }

    #[cfg(unix)]
    #[test]
    fn a_program_is_found_on_path_but_not_a_folder_or_a_missing_one() {
        let sh = which("sh").unwrap();
        assert!(sh.ends_with("/sh") && Path::new(&sh).is_file(), "{sh}");
        assert_eq!(which("."), None); // every folder on PATH has it, and may be entered
        assert_eq!(which("deckyls-no-such-program"), None);
    }

    #[test]
    fn install_and_uninstall_touch_exactly_the_listed_files() {
        let dir = TempDir::new();
        let files = plan(
            &archive(&[("bin/a", b'0', b"1"), ("share/x/b", b'0', b"2")]),
            &dir.0,
        )
        .unwrap();
        let written = install(&files).unwrap();
        assert_eq!(std::fs::read(dir.join("share/x/b")).unwrap(), b"2");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("bin/a"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o755);
        }
        let mut paths: Vec<String> = written
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        paths.push(dir.join("gone").to_string_lossy().into_owned());
        let folders = ["folder", "other"].map(|name| {
            std::fs::create_dir(dir.join(name)).unwrap();
            dir.join(name).to_string_lossy().into_owned()
        });
        paths.extend(folders.clone());
        let failed: Vec<String> = uninstall(&paths).into_iter().map(|(p, _)| p).collect();
        assert_eq!(failed, folders); // not the one already gone
        assert!(dir.join("share/x").is_dir() && !dir.join("bin/a").exists());
    }

    #[test]
    fn the_manifest_is_kept_and_a_damaged_one_reported() {
        let dir = TempDir::new();
        let path = dir.join("installed.json");
        let mut manifest = Manifest::open(path.clone());
        assert_eq!((manifest.problem.as_str(), manifest.files.len()), ("", 0));
        manifest.save("2.0.0", vec!["/a".into()]).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "{\n \"version\": \"2.0.0\",\n \"files\": [\n  \"/a\"\n ]\n}\n"
        );
        let again = Manifest::open(path.clone());
        assert_eq!(
            (again.version.as_str(), again.files.clone()),
            ("2.0.0", vec!["/a".to_owned()])
        );
        manifest.clear().unwrap();
        assert!(!path.exists());
        std::fs::write(&path, r#"{"version": "2.0.0", "files": ["/a", 1]}"#).unwrap();
        let damaged = Manifest::open(path);
        assert!(
            damaged
                .problem
                .starts_with("DeckyLS's list of installed lsfg-vk files cannot be read ("),
            "{}",
            damaged.problem
        );
        assert!(damaged.files.is_empty());
    }

    /// The list as 1.0.0, 1.0.1 and 1.1.0 wrote it, and one with a wrong version and a key of a newer DeckyLS.
    #[test]
    fn a_list_of_an_earlier_release_is_read_key_by_key() {
        let released = include_str!("testdata/installed-1.1.0.json");
        let dir = TempDir::new();
        let path = dir.join("installed.json");
        std::fs::write(&path, released).unwrap();
        let mut manifest = Manifest::open(path.clone());
        assert_eq!(
            (manifest.problem.as_str(), manifest.version.as_str()),
            ("", "2.0.0")
        );
        assert_eq!(manifest.files.len(), 2);
        manifest.save("2.0.0", manifest.files.clone()).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), released);

        std::fs::write(&path, r#"{"version": 2, "files": ["/a"], "new": {"x": 1}}"#).unwrap();
        let mut manifest = Manifest::open(path.clone());
        assert_eq!(
            (manifest.problem.as_str(), manifest.version.as_str()),
            ("", "")
        );
        assert_eq!(manifest.files, ["/a"]);
        manifest.save("2.1.0", vec!["/b".into()]).unwrap();
        let written: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            written,
            json!({"version": "2.1.0", "files": ["/b"], "new": {"x": 1}})
        );
    }

    /// A path in the archive: anything from a good one to one that climbs out of ~/.local.
    fn any_path() -> impl Strategy<Value = String> {
        let part = select(&["bin", "lib", "share", "etc", "..", ".", "", "é", "..x"][..]);
        let top = select(&["bin/", "./lib/", "share/", "/", ""][..]);
        (top, vec(part, 0..6)).prop_map(|(top, parts)| format!("{top}{}", parts.join("/")))
    }

    /// Files an lsfg-vk release could have: each with its own path under bin, lib or share.
    fn good_files() -> impl Strategy<Value = Vec<(String, Vec<u8>)>> {
        let path = (select(TOP_DIRS), "[a-zé😀 .-]{0,8}");
        vec((path, vec(any::<u8>(), 0..600)), 1..4).prop_map(|files| {
            let named = files.into_iter().enumerate();
            named
                .map(|(n, ((top, name), content))| (format!("{top}/{n}/{name}x"), content))
                .collect()
        })
    }

    fn files_archive(files: &[(String, Vec<u8>)]) -> Vec<u8> {
        let entries: Vec<_> = files
            .iter()
            .map(|(name, content)| (name.as_str(), b'0', content.as_slice()))
            .collect();
        archive(&entries)
    }

    /// Any archive gives files under bin, lib or share of the prefix, or a refusal the panel can show.
    fn planned_or_refused(data: &[u8]) -> Result<(), TestCaseError> {
        let prefix = Path::new("/home/deck/.local");
        match plan(data, prefix) {
            Ok(files) => {
                prop_assert!(!files.is_empty());
                for (path, _, _) in files {
                    let inside = path.strip_prefix(prefix).unwrap();
                    let normal = |c| matches!(c, std::path::Component::Normal(_));
                    prop_assert!(inside.components().all(normal), "{path:?}");
                    prop_assert!(
                        TOP_DIRS.iter().any(|top| inside.starts_with(top)),
                        "{path:?}"
                    );
                }
            }
            Err(e) => prop_assert_eq!(e.name(), INSTALL_ERROR),
        }
        Ok(())
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn every_file_of_an_archive_is_planned_unless_one_is_outside(
            mut files in good_files(),
            at in any::<Index>(),
            outside in "(/|\\.\\./|etc/|bin/\\.\\./\\.\\./)[a-z]{1,8}",
        ) {
            let prefix = Path::new("/p");
            let wanted: Vec<Planned> = files.iter().map(|(n, c)| (prefix.join(n), c.clone(), 0o777)).collect();
            prop_assert_eq!(plan(&files_archive(&files), prefix).unwrap(), wanted);
            files.insert(at.index(files.len() + 1), (outside, vec![]));
            prop_assert!(plan(&files_archive(&files), prefix).is_err());
        }

        #[test]
        fn no_entry_lands_outside_the_prefix(
            // the kinds: files, links, devices, folders, and headers that describe the next entry
            entries in vec((any_path(), select(&b"\x000123567SLKxgZ"[..]), any_path()), 1..5),
        ) {
            let entries: Vec<_> = entries.iter().map(|(n, kind, c)| (n.as_str(), *kind, c.as_bytes())).collect();
            planned_or_refused(&archive(&entries))?;
        }

        #[test]
        fn any_bytes_are_refused(data in vec(any::<u8>(), 0..1200)) {
            prop_assert!(plan(&data, Path::new("/p")).is_err());
            prop_assert!(plan(&xz(&data), Path::new("/p")).is_err());
        }

        #[test]
        fn a_cut_archive_is_refused(files in good_files(), cut in any::<Index>()) {
            let data = files_archive(&files);
            prop_assert!(plan(&data[..cut.index(data.len())], Path::new("/p")).is_err());
        }

        #[test]
        fn a_damaged_tar_is_planned_or_refused(files in good_files(), at in any::<Index>(), byte in any::<u8>()) {
            let mut tar = vec![];
            lzma_rust2::XzReader::new(files_archive(&files).as_slice(), false).read_to_end(&mut tar).unwrap();
            let at = at.index(tar.len());
            planned_or_refused(&xz(&tar[..at]))?;
            tar[at] = byte;
            planned_or_refused(&xz(&tar))?;
        }
    }
}
