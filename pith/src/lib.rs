//! pith library surface — exposed so integration tests can drive the AST engine
//! directly (without spawning the binary). The `main` binary is a thin CLI over this.

pub mod cache;
pub mod cli;
pub mod edit;
pub mod lang;
pub mod model;
pub mod output;
pub mod query;
pub mod read;
pub mod resolve;
pub mod review;
pub mod verbs;
pub mod walk;

/// Restore the default SIGPIPE handler.
///
/// Rust ignores SIGPIPE, so a write to a closed pipe returns an error and the standard
/// print macros panic on it: `zest grove map | head` exited 101 with a backtrace instead
/// of stopping quietly, which is exactly how an agent pipes a board it only wants the top
/// of. Every entry point calls this first — the tools are Unix tools, and a Unix tool
/// dies quietly when its reader goes away.
pub fn restore_sigpipe() {
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}
