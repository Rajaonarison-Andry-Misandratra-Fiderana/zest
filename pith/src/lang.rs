//! Language abstraction. The engine (walk, output contract, budget, graph, ranking)
//! is language-agnostic; everything that differs between C, JavaScript/TypeScript and
//! PHP lives here: the grammar, the per-command AST queries, and the handful of
//! node-kind decisions the matchers make. Adding a language = one variant + its pack,
//! never a change to the engine.
//!
//! Node kinds were read straight from each grammar's parse tree (`to_sexp`), so the
//! queries match the real AST, not a guess.

use std::path::Path;
use tree_sitter::{Language, Node};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Lang {
    C,
    Cpp,
    Rust,
    Js,
    Ts,
    Tsx,
    Php,
}

use Lang::*;

impl Lang {
    /// Every supported language — used to precompile query packs up front.
    pub const ALL: [Lang; 7] = [C, Cpp, Rust, Js, Ts, Tsx, Php];

    /// Detect the language from a file extension. None → not a supported source file.
    /// `.c`/`.h` stay C (C-first, and the C grammar is what the C tests pin); the
    /// idiomatic C++ extensions get the real C++ grammar (classes / namespaces /
    /// templates / `::`), which the C grammar cannot see.
    pub fn from_path(p: &Path) -> Option<Lang> {
        match p.extension().and_then(|e| e.to_str())? {
            "c" | "h" => Some(C),
            "cc" | "cpp" | "cxx" | "c++" | "hpp" | "hh" | "hxx" | "h++" | "ipp" | "tpp" => Some(Cpp),
            "rs" => Some(Rust),
            "js" | "jsx" | "mjs" | "cjs" => Some(Js),
            "ts" | "mts" | "cts" => Some(Ts),
            "tsx" => Some(Tsx),
            "php" | "phtml" => Some(Php),
            _ => None,
        }
    }

    /// File extensions pith walks, across all languages.
    pub const EXTS: &'static [&'static str] = &[
        "c", "h", // C
        "cc", "cpp", "cxx", "c++", "hpp", "hh", "hxx", "h++", "ipp", "tpp", // C++
        "rs", // Rust
        "js", "jsx", "mjs", "cjs", // JavaScript
        "ts", "mts", "cts", "tsx", // TypeScript
        "php", "phtml", // PHP
    ];

    pub fn ts_language(self) -> Language {
        match self {
            C => tree_sitter_c::language(),
            Cpp => tree_sitter_cpp::language(),
            Rust => tree_sitter_rust::language(),
            Js => tree_sitter_javascript::language(),
            Ts => tree_sitter_typescript::language_typescript(),
            Tsx => tree_sitter_typescript::language_tsx(),
            Php => tree_sitter_php::language_php(),
        }
    }

    // ── per-command query source (None = command not applicable) ─────────────

    pub fn defs_q(self) -> &'static str {
        match self {
            C => DEFS_C,
            Cpp => DEFS_CPP,
            Rust => DEFS_RUST,
            Js => DEFS_JS,
            Ts | Tsx => DEFS_TS,
            Php => DEFS_PHP,
        }
    }
    pub fn refs_q(self) -> &'static str {
        match self {
            C => REFS_C,
            Cpp => REFS_CPP,
            Rust => REFS_RUST,
            Js => REFS_JS,
            Ts | Tsx => REFS_TS,
            Php => REFS_PHP,
        }
    }
    pub fn calls_q(self) -> &'static str {
        match self {
            C => CALLS_C,
            Cpp => CALLS_CPP,
            Rust => CALLS_RUST,
            Js | Ts | Tsx => CALLS_JS,
            Php => CALLS_PHP,
        }
    }
    pub fn writes_q(self) -> &'static str {
        match self {
            C => WRITES_C,
            Cpp => WRITES_C,
            Rust => WRITES_RUST,
            Js | Ts | Tsx => WRITES_JS,
            Php => WRITES_PHP,
        }
    }
    pub fn members_q(self) -> &'static str {
        match self {
            C => MEMBERS_C,
            Cpp => MEMBERS_CPP,
            Rust => MEMBERS_RUST,
            Js => MEMBERS_JS,
            Ts | Tsx => MEMBERS_TS,
            Php => MEMBERS_PHP,
        }
    }
    /// Broad symbol query — a SUPERSET of `defs_q` that also captures struct/union
    /// fields, enum constants and class properties. Used by `symbols`/`verify exists`
    /// so a real field or enumerator (e.g. a config-struct member) is never reported as
    /// "not found / hallucinated". Kept SEPARATE from `defs_q` on purpose: the call graph
    /// (`dead`/`reachable`) must stay function-scoped, so it keeps using `defs_q`.
    pub fn symbols_q(self) -> &'static str {
        match self {
            C => SYMBOLS_C,
            Cpp => SYMBOLS_CPP,
            Rust => SYMBOLS_RUST,
            Js => SYMBOLS_JS,
            Ts | Tsx => SYMBOLS_TS,
            Php => SYMBOLS_PHP,
        }
    }

    // ── node-kind decisions used by the matchers ─────────────────────────────

    /// Is `kind` a leaf name node (an identifier the query can compare by text)?
    pub fn is_leaf(self, kind: &str) -> bool {
        match self {
            C => matches!(kind, "identifier" | "field_identifier" | "type_identifier"),
            Cpp => matches!(kind, "identifier" | "field_identifier" | "type_identifier" | "namespace_identifier"),
            Rust => matches!(kind, "identifier" | "field_identifier" | "type_identifier"),
            Js => matches!(kind, "identifier" | "property_identifier" | "shorthand_property_identifier"),
            Ts | Tsx => matches!(
                kind,
                "identifier" | "property_identifier" | "type_identifier" | "shorthand_property_identifier"
            ),
            Php => kind == "name",
        }
    }

    /// If `n` is a member-access node (`a.b`, `a->b`, `a::b`), return the field node —
    /// the symbol actually named. Used both for writes (`obj.field = …`) and to resolve
    /// the target of a method call.
    pub fn member_field<'a>(self, n: Node<'a>) -> Option<Node<'a>> {
        match self {
            C => (n.kind() == "field_expression").then(|| n.child_by_field_name("field")).flatten(),
            // C++: `a.b`/`a->b` (field_expression) and `A::b` (qualified_identifier) both
            // resolve to the trailing name — so `ns::foo()` attributes to `foo`.
            Cpp => match n.kind() {
                "field_expression" => n.child_by_field_name("field"),
                "qualified_identifier" => n.child_by_field_name("name"),
                _ => None,
            },
            // Rust: `a.b` (field_expression) and `A::b` (scoped_identifier) → trailing name.
            Rust => match n.kind() {
                "field_expression" => n.child_by_field_name("field"),
                "scoped_identifier" => n.child_by_field_name("name"),
                _ => None,
            },
            Js | Ts | Tsx => {
                (n.kind() == "member_expression").then(|| n.child_by_field_name("property")).flatten()
            }
            Php => matches!(
                n.kind(),
                "member_access_expression" | "member_call_expression" | "scoped_call_expression"
            )
            .then(|| n.child_by_field_name("name"))
            .flatten(),
        }
    }

    /// Node kinds base_ident descends through (declarators / value wrappers).
    pub fn is_wrapper(self, kind: &str) -> bool {
        matches!(
            kind,
            "function_declarator"
                | "pointer_declarator"
                | "array_declarator"
                | "parenthesized_declarator"
                | "reference_declarator" // C++ `int& x`
                | "structured_binding_declarator" // C++ `auto [a,b]`
                | "pointer_expression"
                | "reference_expression" // Rust `&x`
                | "subscript_expression"
                | "parenthesized_expression"
                | "init_declarator"
                | "variable_name" // PHP $x wraps (name)
        )
    }

    /// Is `kind` a function/method definition (an enclosing scope for `callers`)?
    pub fn is_def_kind(self, kind: &str) -> bool {
        match self {
            C => kind == "function_definition",
            Cpp => matches!(kind, "function_definition" | "lambda_expression"),
            Rust => matches!(kind, "function_item" | "function_signature_item" | "closure_expression"),
            Js | Ts | Tsx => matches!(
                kind,
                "function_declaration"
                    | "generator_function_declaration"
                    | "method_definition"
                    | "arrow_function"
                    | "function_expression"
            ),
            Php => matches!(kind, "function_definition" | "method_declaration"),
        }
    }

    /// Is `kind` a member declaration inside a class/struct/interface body (`members`)?
    pub fn is_member_child(self, kind: &str) -> bool {
        match self {
            C => kind == "field_declaration",
            Cpp => matches!(kind, "field_declaration" | "function_definition" | "declaration"),
            Rust => matches!(kind, "field_declaration" | "enum_variant" | "function_item" | "function_signature_item" | "const_item"),
            Js => matches!(kind, "method_definition" | "field_definition"),
            Ts | Tsx => matches!(
                kind,
                "method_definition"
                    | "public_field_definition"
                    | "field_definition"
                    | "property_signature"
                    | "method_signature"
            ),
            Php => matches!(kind, "property_declaration" | "method_declaration" | "const_declaration"),
        }
    }

    /// True if `n` sits in the callee position of a call (so `dispatch` can reject it —
    /// it's a call, not a value-use).
    pub fn is_callee(self, n: Node) -> bool {
        let p = match n.parent() {
            Some(p) => p,
            None => return false,
        };
        let is = |field: &str| p.child_by_field_name(field).map(|c| c.id()) == Some(n.id());
        match self {
            C | Js | Ts | Tsx => p.kind() == "call_expression" && is("function"),
            // C++/Rust: direct `f()`; a macro invocation `m!()` (Rust); OR `n` is the
            // trailing name of a qualified/member function node (`A::f()`, `x.f()`) that
            // is itself the thing being called — walk one level up to confirm.
            Cpp | Rust => {
                if p.kind() == "call_expression" && is("function") {
                    return true;
                }
                if self == Rust && p.kind() == "macro_invocation" && is("macro") {
                    return true;
                }
                let holder = matches!(p.kind(), "qualified_identifier" | "scoped_identifier" | "field_expression");
                let field = if p.kind() == "field_expression" { "field" } else { "name" };
                if holder && p.child_by_field_name(field).map(|c| c.id()) == Some(n.id()) {
                    if let Some(gp) = p.parent() {
                        return gp.kind() == "call_expression"
                            && gp.child_by_field_name("function").map(|c| c.id()) == Some(p.id());
                    }
                }
                false
            }
            Php => {
                (p.kind() == "function_call_expression" && is("function"))
                    || (matches!(p.kind(), "member_call_expression" | "scoped_call_expression") && is("name"))
            }
        }
    }
}

// ── comment / attribute node kinds (grammar-independent) ────────────────────

/// Is `kind` a comment node? Grammars disagree on the name: C/C++/JS/TS/PHP emit
/// `comment`, tree-sitter-rust splits it into `line_comment` / `block_comment`. Without
/// the Rust names, every `///` doc block in a Rust file is invisible.
pub fn is_comment_kind(kind: &str) -> bool {
    matches!(kind, "comment" | "line_comment" | "block_comment")
}

/// Is `kind` an annotation that sits BETWEEN a doc block and the item it documents
/// (`#[derive(…)]`, `@Override`, a TS decorator)? Stepped over when walking up to the
/// doc, otherwise an attributed item reads as undocumented.
pub fn is_attr_kind(kind: &str) -> bool {
    matches!(kind, "attribute_item" | "inner_attribute_item" | "attribute" | "decorator" | "attribute_list")
}

// ── C ────────────────────────────────────────────────────────────────────────

const DEFS_C: &str = r#"
    (function_definition declarator: (_) @decl) @fn
    (declaration declarator: (function_declarator declarator: (_) @decl)) @proto
    (struct_specifier name: (type_identifier) @decl) @agg
    (union_specifier name: (type_identifier) @decl) @agg
    (enum_specifier name: (type_identifier) @decl) @agg
    (type_definition declarator: (_) @decl) @td
    (preproc_def name: (identifier) @decl) @macro
    (preproc_function_def name: (identifier) @decl) @macro
"#;
const REFS_C: &str = r#"
    (identifier) @id
    (field_identifier) @id
    (type_identifier) @id
"#;
const CALLS_C: &str = r#"(call_expression function: (_) @fn arguments: (argument_list) @args) @call"#;
const WRITES_C: &str = r#"
    (assignment_expression left: (_) @lhs) @w
    (init_declarator declarator: (_) @lhs) @w
    (update_expression argument: (_) @lhs) @w
"#;
const MEMBERS_C: &str = r#"
    (struct_specifier name: (type_identifier) @n body: (field_declaration_list) @body)
    (union_specifier  name: (type_identifier) @n body: (field_declaration_list) @body)
"#;
// Broad: DEFS_C + struct/union fields + enum constants. The kind is read from the
// non-`decl` capture name (fn/proto/struct/union/enum/typedef/macro/field/enumconst).
const SYMBOLS_C: &str = r#"
    (function_definition declarator: (_) @decl) @fn
    (declaration declarator: (function_declarator declarator: (_) @decl)) @proto
    (struct_specifier name: (type_identifier) @decl) @struct
    (union_specifier name: (type_identifier) @decl) @union
    (enum_specifier name: (type_identifier) @decl) @enum
    (type_definition declarator: (_) @decl) @typedef
    (preproc_def name: (identifier) @decl) @macro
    (preproc_function_def name: (identifier) @decl) @macro
    (field_declaration declarator: (_) @decl) @field
    (enumerator name: (identifier) @decl) @enumconst
"#;

// ── JavaScript ─────────────────────────────────────────────────────────────

const DEFS_JS: &str = r#"
    (function_declaration name: (identifier) @decl) @fn
    (generator_function_declaration name: (identifier) @decl) @fn
    (method_definition name: (property_identifier) @decl) @fn
    (class_declaration name: (identifier) @decl) @agg
    (variable_declarator name: (identifier) @decl value: (arrow_function)) @fn
    (variable_declarator name: (identifier) @decl value: (function_expression)) @fn
"#;
const REFS_JS: &str = r#"
    (identifier) @id
    (property_identifier) @id
    (shorthand_property_identifier) @id
"#;
const CALLS_JS: &str = r#"(call_expression function: (_) @fn arguments: (arguments) @args) @call"#;
const WRITES_JS: &str = r#"
    (assignment_expression left: (_) @lhs) @w
    (augmented_assignment_expression left: (_) @lhs) @w
    (variable_declarator name: (_) @lhs) @w
    (update_expression argument: (_) @lhs) @w
"#;
const MEMBERS_JS: &str = r#"
    (class_declaration name: (identifier) @n body: (class_body) @body)
"#;
const SYMBOLS_JS: &str = r#"
    (function_declaration name: (identifier) @decl) @fn
    (generator_function_declaration name: (identifier) @decl) @fn
    (method_definition name: (property_identifier) @decl) @fn
    (class_declaration name: (identifier) @decl) @class
    (variable_declarator name: (identifier) @decl value: (arrow_function)) @fn
    (variable_declarator name: (identifier) @decl value: (function_expression)) @fn
    (field_definition property: (property_identifier) @decl) @field
"#;

// ── TypeScript (+ TSX) ─────────────────────────────────────────────────────

const DEFS_TS: &str = r#"
    (function_declaration name: (identifier) @decl) @fn
    (generator_function_declaration name: (identifier) @decl) @fn
    (method_definition name: (property_identifier) @decl) @fn
    (class_declaration name: (type_identifier) @decl) @agg
    (abstract_class_declaration name: (type_identifier) @decl) @agg
    (variable_declarator name: (identifier) @decl value: (arrow_function)) @fn
    (variable_declarator name: (identifier) @decl value: (function_expression)) @fn
    (interface_declaration name: (type_identifier) @decl) @agg
    (type_alias_declaration name: (type_identifier) @decl) @td
    (enum_declaration name: (identifier) @decl) @agg
"#;
const REFS_TS: &str = r#"
    (identifier) @id
    (property_identifier) @id
    (type_identifier) @id
    (shorthand_property_identifier) @id
"#;
const MEMBERS_TS: &str = r#"
    (class_declaration name: (type_identifier) @n body: (class_body) @body)
    (abstract_class_declaration name: (type_identifier) @n body: (class_body) @body)
    (interface_declaration name: (type_identifier) @n body: (interface_body) @body)
"#;
const SYMBOLS_TS: &str = r#"
    (function_declaration name: (identifier) @decl) @fn
    (generator_function_declaration name: (identifier) @decl) @fn
    (method_definition name: (property_identifier) @decl) @fn
    (class_declaration name: (type_identifier) @decl) @class
    (abstract_class_declaration name: (type_identifier) @decl) @class
    (variable_declarator name: (identifier) @decl value: (arrow_function)) @fn
    (variable_declarator name: (identifier) @decl value: (function_expression)) @fn
    (interface_declaration name: (type_identifier) @decl) @interface
    (type_alias_declaration name: (type_identifier) @decl) @typedef
    (enum_declaration name: (identifier) @decl) @enum
    (public_field_definition name: (property_identifier) @decl) @field
    (property_signature name: (property_identifier) @decl) @field
"#;

// ── PHP ────────────────────────────────────────────────────────────────────

const DEFS_PHP: &str = r#"
    (function_definition name: (name) @decl) @fn
    (method_declaration name: (name) @decl) @fn
    (class_declaration name: (name) @decl) @agg
    (interface_declaration name: (name) @decl) @agg
    (trait_declaration name: (name) @decl) @agg
    (enum_declaration name: (name) @decl) @agg
"#;
// `@id` — bare identifiers used as values (function-name callbacks written unquoted).
// `@str` — the contents of string literals: PHP's dominant callback idiom is the
// *string* function name (`schedule("on_tick")`, `usort($a, "cmp")`,
// `call_user_func("f")`, `$fn()` with `$fn = "f"`). `string_content` is the shared
// child of both `(string …)` (single-quoted) and `(encapsed_string …)` (double-quoted),
// and carries no quote characters, so one capture covers both. The merge keeps only the
// contents that name a defined function, so over-capturing plain strings is harmless.
const REFS_PHP: &str = r#"[(name) @id (string_content) @str]"#;
const CALLS_PHP: &str = r#"
    (function_call_expression function: (_) @fn arguments: (arguments) @args) @call
    (member_call_expression name: (_) @fn arguments: (arguments) @args) @call
    (scoped_call_expression name: (_) @fn arguments: (arguments) @args) @call
"#;
const WRITES_PHP: &str = r#"
    (assignment_expression left: (_) @lhs) @w
    (augmented_assignment_expression left: (_) @lhs) @w
    (update_expression argument: (_) @lhs) @w
"#;
const MEMBERS_PHP: &str = r#"
    (class_declaration name: (name) @n body: (declaration_list) @body)
    (interface_declaration name: (name) @n body: (declaration_list) @body)
    (trait_declaration name: (name) @n body: (declaration_list) @body)
"#;
const SYMBOLS_PHP: &str = r#"
    (function_definition name: (name) @decl) @fn
    (method_declaration name: (name) @decl) @fn
    (class_declaration name: (name) @decl) @class
    (interface_declaration name: (name) @decl) @interface
    (trait_declaration name: (name) @decl) @trait
    (enum_declaration name: (name) @decl) @enum
    (property_element (variable_name (name) @decl)) @field
    (const_element (name) @decl) @const
"#;

// ── C++ (tree-sitter-cpp: a superset of C) ──────────────────────────────────
// Reuses the C shapes (function_definition / struct / union / enum / typedef / macro)
// and adds the constructs the C grammar can't see: classes, namespaces, and — via
// `member_field` on `qualified_identifier` — out-of-line methods `Ret Class::m(){…}`.

const DEFS_CPP: &str = r#"
    (function_definition declarator: (_) @decl) @fn
    (declaration declarator: (function_declarator declarator: (_) @decl)) @proto
    (field_declaration declarator: (function_declarator declarator: (_) @decl)) @proto
    (struct_specifier name: (type_identifier) @decl) @agg
    (union_specifier name: (type_identifier) @decl) @agg
    (class_specifier name: (type_identifier) @decl) @agg
    (enum_specifier name: (type_identifier) @decl) @agg
    (type_definition declarator: (_) @decl) @td
    (alias_declaration name: (type_identifier) @decl) @td
    (preproc_def name: (identifier) @decl) @macro
    (preproc_function_def name: (identifier) @decl) @macro
    (namespace_definition name: (namespace_identifier) @decl) @agg
"#;
const REFS_CPP: &str = r#"
    (identifier) @id
    (field_identifier) @id
    (type_identifier) @id
    (namespace_identifier) @id
"#;
const CALLS_CPP: &str = r#"(call_expression function: (_) @fn arguments: (argument_list) @args) @call"#;
const MEMBERS_CPP: &str = r#"
    (struct_specifier name: (type_identifier) @n body: (field_declaration_list) @body)
    (union_specifier  name: (type_identifier) @n body: (field_declaration_list) @body)
    (class_specifier  name: (type_identifier) @n body: (field_declaration_list) @body)
"#;
const SYMBOLS_CPP: &str = r#"
    (function_definition declarator: (_) @decl) @fn
    (declaration declarator: (function_declarator declarator: (_) @decl)) @proto
    (struct_specifier name: (type_identifier) @decl) @struct
    (union_specifier name: (type_identifier) @decl) @union
    (class_specifier name: (type_identifier) @decl) @class
    (enum_specifier name: (type_identifier) @decl) @enum
    (type_definition declarator: (_) @decl) @typedef
    (alias_declaration name: (type_identifier) @decl) @typedef
    (preproc_def name: (identifier) @decl) @macro
    (preproc_function_def name: (identifier) @decl) @macro
    (namespace_definition name: (namespace_identifier) @decl) @namespace
    (field_declaration declarator: (_) @decl) @field
    (enumerator name: (identifier) @decl) @enumconst
"#;

// ── Rust (tree-sitter-rust) ─────────────────────────────────────────────────
// Functions live in `function_item` (free, and inside `impl`/`trait` bodies); methods
// resolve through `scoped_identifier` (`T::f`) and `field_expression` (`x.f`) via
// `member_field`. Macro calls (`m!()`) are edges too.

const DEFS_RUST: &str = r#"
    (function_item name: (identifier) @decl) @fn
    (function_signature_item name: (identifier) @decl) @proto
    (struct_item name: (type_identifier) @decl) @agg
    (union_item name: (type_identifier) @decl) @agg
    (enum_item name: (type_identifier) @decl) @agg
    (trait_item name: (type_identifier) @decl) @agg
    (type_item name: (type_identifier) @decl) @td
    (const_item name: (identifier) @decl) @const
    (static_item name: (identifier) @decl) @const
    (macro_definition name: (identifier) @decl) @macro
    (mod_item name: (identifier) @decl) @agg
"#;
const REFS_RUST: &str = r#"
    (identifier) @id
    (field_identifier) @id
    (type_identifier) @id
"#;
const CALLS_RUST: &str = r#"
    (call_expression function: (_) @fn arguments: (arguments) @args) @call
    (macro_invocation macro: (_) @fn (token_tree) @args) @call
"#;
const WRITES_RUST: &str = r#"
    (assignment_expression left: (_) @lhs) @w
    (compound_assignment_expr left: (_) @lhs) @w
"#;
const MEMBERS_RUST: &str = r#"
    (struct_item name: (type_identifier) @n body: (field_declaration_list) @body)
    (union_item  name: (type_identifier) @n body: (field_declaration_list) @body)
    (enum_item   name: (type_identifier) @n body: (enum_variant_list) @body)
    (trait_item  name: (type_identifier) @n body: (declaration_list) @body)
"#;
const SYMBOLS_RUST: &str = r#"
    (function_item name: (identifier) @decl) @fn
    (function_signature_item name: (identifier) @decl) @proto
    (struct_item name: (type_identifier) @decl) @struct
    (union_item name: (type_identifier) @decl) @union
    (enum_item name: (type_identifier) @decl) @enum
    (trait_item name: (type_identifier) @decl) @trait
    (type_item name: (type_identifier) @decl) @typedef
    (const_item name: (identifier) @decl) @const
    (static_item name: (identifier) @decl) @const
    (macro_definition name: (identifier) @decl) @macro
    (mod_item name: (identifier) @decl) @namespace
    (field_declaration name: (field_identifier) @decl) @field
    (enum_variant name: (identifier) @decl) @enumconst
"#;
