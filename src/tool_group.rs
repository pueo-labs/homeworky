//! Child programs that end together with everything they started.
//!
//! A recorder or speech tool may be a wrapper script, so stopping only the direct child can
//! leave the real program running with the microphone open. On Unix each program gets its own
//! process group and a tiny shell that guards it. homeworky holds a pipe to that shell. A line
//! on the pipe passes a signal to the group, and when the pipe closes the whole group is
//! killed. The system closes the pipe when homeworky itself ends for any reason, so a closed
//! window or a killed command line leaves nothing behind.
//!
//! On Windows the standard library has no job objects. `taskkill /T` ends the tree when
//! homeworky asks for it, and a homeworky that is killed cannot do so.

use std::io;
use std::process::{Child, Command, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(10);

#[cfg(unix)]
const GUARD: &str = "while read -r s; do kill -s \"$s\" -- \"-$1\" 2>/dev/null; done; kill -s KILL -- \"-$1\" 2>/dev/null";

/// A running program and everything it started. Dropping it ends all of them without waiting.
#[derive(Debug)]
pub(crate) struct ToolGroup {
    child: Option<Child>,
    #[cfg(unix)]
    guard: Option<Child>,
}

impl ToolGroup {
    /// Starts `cmd` in a group of its own.
    pub(crate) fn spawn(cmd: &mut Command) -> io::Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            use std::process::Stdio;
            let child = cmd.process_group(0).spawn()?;
            // Its own group, so that Ctrl-C in a terminal does not end the guard first.
            let guard = Command::new("/bin/sh")
                .args(["-c", GUARD, "sh", &child.id().to_string()])
                .env_clear()
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()
                .ok();
            Ok(Self {
                child: Some(child),
                guard,
            })
        }
        #[cfg(not(unix))]
        {
            Ok(Self {
                child: Some(cmd.spawn()?),
            })
        }
    }

    /// The direct child, for its pipes.
    pub(crate) const fn child(&mut self) -> Option<&mut Child> {
        self.child.as_mut()
    }

    /// The exit status, once the direct child has ended.
    pub(crate) fn status(&mut self) -> io::Result<Option<ExitStatus>> {
        self.child.as_mut().map_or(Ok(None), Child::try_wait)
    }

    /// Asks the whole group to finish by itself, so a recorder can hand over its last sound.
    /// Windows has no such request for a program without a window.
    #[cfg_attr(not(unix), allow(clippy::missing_const_for_fn, clippy::unused_self))]
    pub(crate) fn ask_to_stop(&mut self) {
        #[cfg(unix)]
        if let Some(pipe) = self.guard.as_mut().and_then(|g| g.stdin.as_mut()) {
            use std::io::Write;
            let _ = pipe.write_all(b"TERM\n");
        }
    }

    /// Ends the whole group now. Returns at once: cleaning up happens on another thread.
    pub(crate) fn end(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        #[cfg(unix)]
        let mut guard = self.guard.take();
        #[cfg(unix)]
        {
            // Closing the pipe tells the guard to kill the group.
            drop(guard.as_mut().and_then(|g| g.stdin.take()));
            let _ = child.kill();
        }
        thread::spawn(move || {
            #[cfg(unix)]
            if let Some(guard) = guard.as_mut() {
                let _ = guard.wait();
            }
            #[cfg(windows)]
            {
                // The tree can only be walked while its first program still runs.
                let mut tree = Command::new("taskkill");
                crate::listen::hide_console(&mut tree);
                let _ = tree
                    .args(["/T", "/F", "/PID", &child.id().to_string()])
                    .output();
                let _ = child.kill();
            }
            let _ = child.wait();
        });
    }
}

impl Drop for ToolGroup {
    fn drop(&mut self) {
        self.end();
    }
}

/// Waits until `done` or the time is up. Returns whether it was done.
pub(crate) fn wait_for(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    loop {
        if done() {
            return true;
        }
        if started.elapsed() >= limit {
            return false;
        }
        thread::sleep(POLL);
    }
}
