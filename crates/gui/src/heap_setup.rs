// SPDX-License-Identifier: GPL-3.0-or-later
//! "Set up driver": runs a port's own shader heap command, only after the
//! user clicked. VIrage itself writes nothing into the driver.

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use virage_model::shader_heap::{HeapState, join_args, setup_args};
use virage_sys::elevate::{Elevated, run_as_admin};

const HELP_LIMIT: Duration = Duration::from_secs(10);
const SETUP_LIMIT: Duration = Duration::from_secs(120);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub enum Stage {
    /// Asking the port for its command.
    Asking(Receiver<Result<Vec<String>, String>>),
    /// The command is known; waiting for the user.
    Ready(Vec<String>),
    /// The administrator prompt or the command is open.
    Running(Receiver<Result<String, String>>),
    Done(Result<String, String>),
}

pub struct HeapSetup {
    pub program: PathBuf,
    pub stage: Stage,
}

impl HeapSetup {
    /// Only for programs [`crate::orchestrator::is_title_runner`] knows.
    pub fn new(program: PathBuf) -> Self {
        let (tx, rx) = channel();
        let exe = program.clone();
        std::thread::spawn(move || {
            let _ = tx.send(find_command(&exe));
        });
        Self {
            program,
            stage: Stage::Asking(rx),
        }
    }

    /// The command as the user can type it in an administrator prompt.
    pub fn command_text(&self, args: &[String]) -> String {
        format!("& '{}' {}", self.program.display().to_string().replace('\'', "''"), join_args(args))
    }

    pub fn start(&mut self) {
        let Stage::Ready(args) = &self.stage else {
            return;
        };
        let (tx, rx) = channel();
        let (program, args) = (self.program.clone(), args.clone());
        std::thread::spawn(move || {
            let _ = tx.send(set_up(&program, &args));
        });
        self.stage = Stage::Running(rx);
    }

    /// Moves on when a worker has answered.
    pub fn poll(&mut self) {
        let stopped = || Err("The setup worker stopped.".to_owned());
        let next = match &self.stage {
            Stage::Asking(rx) => match rx.try_recv() {
                Ok(Ok(args)) => Stage::Ready(args),
                Ok(Err(e)) => Stage::Done(Err(e)),
                Err(TryRecvError::Disconnected) => Stage::Done(stopped()),
                Err(TryRecvError::Empty) => return,
            },
            Stage::Running(rx) => match rx.try_recv() {
                Ok(result) => Stage::Done(result),
                Err(TryRecvError::Disconnected) => Stage::Done(stopped()),
                Err(TryRecvError::Empty) => return,
            },
            _ => return,
        };
        self.stage = next;
    }
}

fn find_command(program: &Path) -> Result<Vec<String>, String> {
    let help = output_of(program, &["nv-profile", "--help"], HELP_LIMIT)?;
    setup_args(&help).ok_or_else(|| {
        "This build has no setup command that VIrage knows. Start the port once with its own launcher and set the shader heap there.".to_owned()
    })
}

/// What a short command prints. It is ended after `limit`.
fn output_of(program: &Path, args: &[&str], limit: Duration) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(args)
        .current_dir(program.parent().unwrap_or(Path::new(".")))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("Cannot start {}: {e}", program.display()))?;
    let out = child.stdout.take();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(out) = out {
            let _ = out.take(256 * 1024).read_to_end(&mut bytes);
        }
        let _ = tx.send(bytes);
    });
    let end = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("The port did not answer when asked for its setup command.".to_owned());
            }
        }
    }
    let bytes = rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn set_up(program: &Path, args: &[String]) -> Result<String, String> {
    let ended = run_as_admin(program, &join_args(args), SETUP_LIMIT)?;
    outcome(&ended, crate::orchestrator::heap_state(program), program)
}

/// Success is what the driver says afterwards, not the exit code.
fn outcome(ended: &Elevated, now: HeapState, program: &Path) -> Result<String, String> {
    match (ended, now) {
        (Elevated::Declined, _) => {
            Err("Nothing was changed: the administrator prompt was declined.".to_owned())
        }
        (Elevated::TimedOut, _) => Err(
            "The setup command is still running after two minutes. Check the value again later."
                .to_owned(),
        ),
        (Elevated::Exited(_), HeapState::Set(n)) if !now.is_low(program) => Ok(format!(
            "NVIDIA shader heap is now {} MiB. It applies from the next start of the game.",
            n / 1_048_576
        )),
        (Elevated::Exited(code), _) => Err(format!(
            "The setup command ended (exit code {code}), but the driver does not report 2048 MiB or more. Run the command yourself in an administrator PowerShell to see its message."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_drivers_own_answer_counts_as_success() {
        let outcome = |ended: &Elevated, now| outcome(ended, now, Path::new("larp.exe"));
        let full = HeapState::Set(2048 << 20);
        assert!(outcome(&Elevated::Exited(0), full).is_ok());
        assert!(outcome(&Elevated::Exited(0), HeapState::NotSet).is_err());
        assert!(outcome(&Elevated::Exited(0), HeapState::Unavailable).is_err());
        assert!(outcome(&Elevated::Exited(1), HeapState::Set(512 << 20)).is_err());
        assert!(outcome(&Elevated::Declined, full).is_err());
        assert!(outcome(&Elevated::TimedOut, full).is_err());
    }

    #[test]
    fn a_program_that_does_not_answer_is_ended() {
        let root = std::env::var_os("SystemRoot").unwrap();
        let exe = Path::new(&root).join("System32").join("ping.exe");
        let started = Instant::now();
        assert!(output_of(&exe, &["-n", "30", "127.0.0.1"], Duration::from_millis(300)).is_err());
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(!output_of(&exe, &["-?"], HELP_LIMIT).unwrap().is_empty());
    }

    #[test]
    fn a_missing_program_is_an_error() {
        assert!(output_of(Path::new("C:\\none\\larp.exe"), &[], HELP_LIMIT).is_err());
    }
}
