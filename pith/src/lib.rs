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
pub mod review;
pub mod verbs;
pub mod walk;
