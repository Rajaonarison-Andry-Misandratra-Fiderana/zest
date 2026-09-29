//! Core data types shared across pith: the hit produced by every search and the
//! run-wide options that drive the output contract.

/// One search result. Always a single verbatim source line at `path:line` — the
/// unit of pith's output contract (one line per hit, never a whole function).
#[derive(Clone)]
pub struct Hit {
    pub path: String,   // repo-relative, clickable
    pub line: usize,    // 1-based
    pub col: usize,     // 1-based
    pub kind: Kind,     // for ranking + `--json`
    pub text: String,   // the trimmed source line, byte-for-byte from disk
    pub extra: Option<String>, // e.g. enclosing function for a call site
    pub rank: u8,       // tie-breaker within a file (0 = best; def before proto)
}

impl Hit {
    pub fn new(path: &str, line: usize, col: usize, kind: Kind, text: String) -> Hit {
        Hit { path: path.into(), line, col, kind, text, extra: None, rank: 0 }
    }
}

/// What a hit represents. Ordered by search-intent weight: a definition is worth
/// more than a bare reference, so mixed result sets rank defs first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Def,
    Sig,
    Show,
    Dispatch,
    Write,
    Call,
    Caller,
    Ref,
    Grep,
}

impl Kind {
    pub fn weight(self) -> u8 {
        match self {
            Kind::Def | Kind::Sig | Kind::Show => 0,
            Kind::Dispatch => 1,
            Kind::Write => 1,
            Kind::Call | Kind::Caller => 2,
            Kind::Ref => 3,
            Kind::Grep => 4,
        }
    }
    pub fn tag(self) -> &'static str {
        match self {
            Kind::Def => "def",
            Kind::Sig => "sig",
            Kind::Show => "show",
            Kind::Dispatch => "dispatch",
            Kind::Write => "write",
            Kind::Call => "call",
            Kind::Caller => "caller",
            Kind::Ref => "ref",
            Kind::Grep => "grep",
        }
    }
    /// A multi-line block (its `text` is a line-numbered body, printed as-is).
    pub fn is_block(self) -> bool {
        matches!(self, Kind::Show)
    }
}

/// Run-wide options parsed from the CLI. The output contract lives here: a hard
/// `budget` cap on emitted hits so a search can never flood the caller's context.
pub struct Opts {
    pub budget: usize,     // max hits emitted; rest summarised as "+N more"
    pub context: usize,    // extra lines of context per hit (0 = one line)
    pub json: bool,        // JSONL output for tooling
    pub since: Option<String>, // only files changed since this git ref
    pub path_glob: Option<String>, // restrict to paths containing this substring
    pub arg: Option<String>,   // for `calls`: filter by argument substring
    pub values: bool,      // for `writes`: show distinct RHS values (enum mode)
    pub count: bool,       // print only the hit count
    pub body_file: Option<String>, // apply: file holding the new body text
    pub plan: Option<String>,      // edit: file holding the multi-edit plan ("-" = stdin)
    pub check: Option<String>,     // apply: command to run; roll back if it fails
    pub dry_run: bool,     // apply: show the change, don't write
    pub fmt: bool,         // edit: run the language's formatter on touched files before --check
    pub use_decl: bool,    // apply: replace the whole definition, not just the body
    pub roots: Vec<String>, // dead/reachable: extra entry-point roots (--root, repeatable)
    pub regex: bool,       // grep: treat pattern as a regex (alternation a|b|c, char classes, …)
    pub here: bool,        // walk from the current directory instead of the project root
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            budget: 60,
            context: 0,
            json: false,
            since: None,
            path_glob: None,
            arg: None,
            values: false,
            count: false,
            body_file: None,
            plan: None,
            check: None,
            dry_run: false,
            fmt: false,
            use_decl: false,
            roots: Vec::new(),
            regex: false,
            here: false,
        }
    }
}
