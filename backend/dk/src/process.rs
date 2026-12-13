// SPDX-License-Identifier: BSD-3-Clause
// Shared from DeckyKit (shared/rust/dk): change it there, then `kit sync`.

//! The one way a plugin backend runs another program (`dk_process.py`: `system_env` and `run`).
//!
//! - Children get the system's libraries: `LD_LIBRARY_PATH(_ORIG)`, `LD_PRELOAD`, `LD_AUDIT`, `OPENSSL_CONF`,
//!   `OPENSSL_MODULES`, `PYTHONHOME` and `PYTHONPATH` of Decky's frozen bundle are removed; everything else is passed
//!   on, and a `PATH` exists even when Decky's has none. The plugin's own environment is never changed.
//! - [`run`]: always a timeout (the child is killed, then `TimeoutExpired` with Python's text), stdin from
//!   /dev/null unless input is given, never a shell (an argv list), `LC_ALL=C.UTF-8` by default, a non-zero exit
//!   returned (or `CalledProcessError` with `check`), a missing program a `FileNotFoundError`.
//! - Children start only from the thread of the plugin's event loop: drl-plugin runs everything on one thread that
//!   lives as long as the process, so a parent-death signal (set per *thread* by `PR_SET_PDEATHSIG`) holds for
//!   every child. Never call [`run`] from `spawn_blocking` or another thread of your own.
//!
//! Deliberately not here yet (each comes with the first plugin that needs it): `run_helper`, `spawn` and
//! `session_env`, emulation under FEX (`host_path`).

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;

use crate::Error;

const BLOCKED: [&str; 8] = [
    "LD_LIBRARY_PATH",
    "LD_LIBRARY_PATH_ORIG",
    "LD_PRELOAD",
    "LD_AUDIT",
    "OPENSSL_CONF",
    "OPENSSL_MODULES",
    "PYTHONHOME",
    "PYTHONPATH",
];

/// An environment for a child.
pub type Env = BTreeMap<OsString, OsString>;

/// This process's environment without the loader, OpenSSL and Python path variables of Decky's bundle, plus `extra`.
pub fn system_env(extra: &[(&str, &str)]) -> Env {
    let mut env: Env = std::env::vars_os()
        .filter(|(key, _)| !BLOCKED.iter().any(|b| OsStr::new(b) == key))
        .collect();
    env.entry("PATH".into())
        .or_insert_with(|| "/usr/bin:/bin:/usr/sbin:/sbin".into());
    for (key, value) in extra {
        env.insert(key.into(), value.into());
    }
    env
}

/// How [`run`] runs a program (`subprocess.run`'s arguments).
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// The child's whole environment; `None`: `system_env` with `LC_ALL=C.UTF-8`.
    pub env: Option<Env>,
    /// Bytes for its stdin (otherwise /dev/null).
    pub input: Option<Vec<u8>>,
    /// Its working folder.
    pub cwd: Option<PathBuf>,
    /// A non-zero exit is a `CalledProcessError`.
    pub check: bool,
}

/// What a finished program left (`CompletedProcess`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// Its exit code; `-N` when signal N ended it, as in Python.
    pub returncode: i32,
    /// Its output.
    pub stdout: Vec<u8>,
    /// Its error output.
    pub stderr: Vec<u8>,
}

impl Output {
    /// stdout as text, undecodable bytes replaced (`errors="replace"`).
    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    /// stderr as text, undecodable bytes replaced.
    pub fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

/// `['prog', 'arg']`: Python's `repr` of the argv list, for the texts of its errors.
fn argv_repr<S: AsRef<OsStr>>(argv: &[S]) -> String {
    let parts: Vec<String> = argv
        .iter()
        .map(|a| crate::json::py_repr(&a.as_ref().to_string_lossy()))
        .collect();
    format!("[{}]", parts.join(", "))
}

/// Python's `str(seconds)` of a timeout given in seconds.
fn seconds(timeout: Duration) -> String {
    let secs = timeout.as_secs_f64();
    match secs.fract() == 0.0 {
        true => format!("{secs:.0}"),
        false => crate::json::float_repr(secs),
    }
}

/// `subprocess.run(argv, timeout=...)` with no stdin and the system's libraries (see the module's guarantees).
pub async fn run<S: AsRef<OsStr>>(
    argv: &[S],
    timeout: Duration,
    options: Options,
) -> Result<Output, Error> {
    let Some((program, args)) = argv.split_first() else {
        return Err(Error::new("IndexError", "list index out of range"));
    };
    let mut command = tokio::process::Command::new(program);
    command
        .args(args)
        .env_clear()
        .envs(
            options
                .env
                .clone()
                .unwrap_or_else(|| system_env(&[("LC_ALL", "C.UTF-8")])),
        )
        .stdin(if options.input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(cwd) = &options.cwd {
        command.current_dir(cwd);
    }
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = command.spawn().map_err(|e| {
        let error = Error::from(e);
        let name = program.as_ref().to_string_lossy();
        Error::os(error.errno(), &crate::json::py_repr(&name))
    })?;
    if let (Some(input), Some(mut stdin)) = (options.input, child.stdin.take()) {
        // fed beside the wait: a child that fills its output before reading all input must not block us
        tokio::task::spawn_local(async move {
            let _ = stdin.write_all(&input).await;
        });
    }
    let output = match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Ok(output) => output?,
        // wait_with_output took the child: dropping it kills the program (kill_on_drop) and the runtime reaps it
        Err(_) => {
            let message = format!(
                "Command '{}' timed out after {} seconds",
                argv_repr(argv),
                seconds(timeout)
            );
            return Err(Error::new("TimeoutExpired", message));
        }
    };
    let returncode = code(&output.status);
    if options.check && returncode != 0 {
        let how = match returncode < 0 {
            true => format!(
                "died with <Signals.{}: {}>",
                signal_name(-returncode),
                -returncode
            ),
            false => format!("returned non-zero exit status {returncode}"),
        };
        return Err(Error::new(
            "CalledProcessError",
            format!("Command '{}' {how}.", argv_repr(argv)),
        ));
    }
    Ok(Output {
        returncode,
        stdout: output.stdout,
        stderr: output.stderr,
    })
}

fn code(status: &std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return -signal;
        }
    }
    status.code().unwrap_or(-1)
}

fn signal_name(n: i32) -> &'static str {
    match n {
        1 => "SIGHUP",
        2 => "SIGINT",
        6 => "SIGABRT",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        15 => "SIGTERM",
        _ => "SIG?",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        tokio::task::LocalSet::new().block_on(&runtime, f)
    }

    #[test]
    fn children_get_system_libraries_and_everything_else() {
        // the test's own environment stands in for Decky's: only the listed names go
        let env = system_env(&[("EXTRA", "1")]);
        for name in BLOCKED {
            assert!(!env.contains_key(OsStr::new(name)), "{name}");
        }
        assert!(env.contains_key(OsStr::new("PATH")));
        assert_eq!(env[OsStr::new("EXTRA")], "1");
    }

    #[test]
    fn a_missing_program_is_a_file_not_found_error() {
        let e = block_on(run(
            &["dk-no-such-program"],
            Duration::from_secs(5),
            Options::default(),
        ))
        .unwrap_err();
        assert_eq!(e.name(), "FileNotFoundError");
        assert_eq!(
            e.message(),
            "[Errno 2] No such file or directory: 'dk-no-such-program'"
        );
        assert_eq!(e.shown(), "No such file or directory");
    }

    #[cfg(unix)]
    mod posix {
        use super::*;

        #[test]
        fn run_uses_that_environment_and_a_utf8_locale_without_stdin() {
            let script = "echo \"$LC_ALL|${LD_PRELOAD-unset}\"; cat";
            let out = block_on(run(
                &["/bin/sh", "-c", script],
                Duration::from_secs(5),
                Options::default(),
            ))
            .unwrap();
            assert_eq!(
                (out.returncode, out.stdout_text().as_str()),
                (0, "C.UTF-8|unset\n")
            );
            let env = Some(Env::from([("A".into(), "x".into())]));
            let options = Options {
                env,
                input: Some(b"in".to_vec()),
                ..Default::default()
            };
            let out = block_on(run(
                &["/bin/sh", "-c", "printf \"$A\"; cat"],
                Duration::from_secs(5),
                options,
            ))
            .unwrap();
            assert_eq!(
                out.stdout, b"xin",
                "a given env is used as it is, input reaches the child"
            );
        }

        #[test]
        fn a_hanging_program_is_stopped() {
            let started = std::time::Instant::now();
            let e = block_on(run(
                &["sleep", "10"],
                Duration::from_millis(300),
                Options::default(),
            ))
            .unwrap_err();
            assert_eq!(e.name(), "TimeoutExpired");
            assert_eq!(
                e.message(),
                "Command '['sleep', '10']' timed out after 0.3 seconds"
            );
            assert!(started.elapsed() < Duration::from_secs(3));
        }

        #[test]
        fn exit_codes_and_check_are_subprocess_runs() {
            let out = block_on(run(
                &["/bin/sh", "-c", "echo e >&2; exit 3"],
                Duration::from_secs(5),
                Options::default(),
            ));
            let out = out.unwrap();
            assert_eq!((out.returncode, out.stderr_text().as_str()), (3, "e\n"));
            let check = Options {
                check: true,
                ..Default::default()
            };
            let e = block_on(run(
                &["/bin/sh", "-c", "exit 3"],
                Duration::from_secs(5),
                check.clone(),
            ))
            .unwrap_err();
            assert_eq!(
                e.message(),
                "Command '['/bin/sh', '-c', 'exit 3']' returned non-zero exit status 3."
            );
            let out = block_on(run(
                &["/bin/sh", "-c", "kill -9 $$"],
                Duration::from_secs(5),
                Options::default(),
            ));
            assert_eq!(out.unwrap().returncode, -9);
            let e = block_on(run(
                &["/bin/sh", "-c", "kill -15 $$"],
                Duration::from_secs(5),
                check,
            ))
            .unwrap_err();
            assert_eq!(
                e.message(),
                "Command '['/bin/sh', '-c', 'kill -15 $$']' died with <Signals.SIGTERM: 15>."
            );
        }

        #[test]
        fn output_is_text_and_undecodable_bytes_do_not_fail() {
            let out = block_on(run(
                &["printf", "a\\377b"],
                Duration::from_secs(5),
                Options::default(),
            ))
            .unwrap();
            assert_eq!(out.stdout_text(), "a\u{fffd}b");
        }
    }
}
