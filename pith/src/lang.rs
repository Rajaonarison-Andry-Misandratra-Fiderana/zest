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
    Py,
    Go,
    Java,
    Ruby,
    Cs,
    Kt,
}

use Lang::*;

impl Lang {
    /// Every supported language — used to precompile query packs up front.
    pub const ALL: [Lang; 13] = [C, Cpp, Rust, Js, Ts, Tsx, Php, Py, Go, Java, Ruby, Cs, Kt];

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
            "py" | "pyi" => Some(Py),
            "go" => Some(Go),
            "java" => Some(Java),
            "rb" | "rake" | "gemspec" => Some(Ruby),
            "cs" => Some(Cs),
            // `.kts` is a Kotlin script (Gradle build files, `main.kts`) — same grammar.
            "kt" | "kts" => Some(Kt),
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
        "py", "pyi", // Python
        "go",  // Go
        "java", // Java
        "rb", "rake", "gemspec", // Ruby
        "cs", // C#
        "kt", "kts", // Kotlin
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
            Py => tree_sitter_python::language(),
            Go => tree_sitter_go::language(),
            Java => tree_sitter_java::language(),
            Ruby => tree_sitter_ruby::language(),
            Cs => tree_sitter_c_sharp::language(),
            Kt => tree_sitter_kotlin::language(),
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
            Py => DEFS_PY,
            Go => DEFS_GO,
            Java => DEFS_JAVA,
            Ruby => DEFS_RUBY,
            Cs => DEFS_CS,
            Kt => DEFS_KT,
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
            Py => REFS_PY,
            Go => REFS_GO,
            Java => REFS_JAVA,
            Ruby => REFS_RUBY,
            Cs => REFS_CS,
            Kt => REFS_KT,
        }
    }
    pub fn calls_q(self) -> &'static str {
        match self {
            C => CALLS_C,
            Cpp => CALLS_CPP,
            Rust => CALLS_RUST,
            Js | Ts | Tsx => CALLS_JS,
            Php => CALLS_PHP,
            Py => CALLS_PY,
            Go => CALLS_GO,
            Java => CALLS_JAVA,
            Ruby => CALLS_RUBY,
            Cs => CALLS_CS,
            Kt => CALLS_KT,
        }
    }
    pub fn writes_q(self) -> &'static str {
        match self {
            C => WRITES_C,
            Cpp => WRITES_C,
            Rust => WRITES_RUST,
            Js | Ts | Tsx => WRITES_JS,
            Php => WRITES_PHP,
            Py => WRITES_PY,
            Go => WRITES_GO,
            Java => WRITES_JAVA,
            Ruby => WRITES_RUBY,
            Cs => WRITES_CS,
            Kt => WRITES_KT,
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
            Py => MEMBERS_PY,
            Go => MEMBERS_GO,
            Java => MEMBERS_JAVA,
            Ruby => MEMBERS_RUBY,
            Cs => MEMBERS_CS,
            Kt => MEMBERS_KT,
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
            Py => SYMBOLS_PY,
            Go => SYMBOLS_GO,
            Java => SYMBOLS_JAVA,
            Ruby => SYMBOLS_RUBY,
            Cs => SYMBOLS_CS,
            Kt => SYMBOLS_KT,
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
            Py => kind == "identifier",
            Go => matches!(kind, "identifier" | "field_identifier" | "type_identifier" | "package_identifier"),
            Java => matches!(kind, "identifier" | "type_identifier"),
            Ruby => matches!(kind, "identifier" | "constant" | "simple_symbol"),
            Cs => kind == "identifier",
            // Kotlin splits every name in two: `simple_identifier` for values and
            // functions, `type_identifier` for classes, objects and type aliases.
            Kt => matches!(kind, "simple_identifier" | "type_identifier"),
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
            // Python: `a.b` is (attribute object: … attribute: (identifier)).
            Py => (n.kind() == "attribute").then(|| n.child_by_field_name("attribute")).flatten(),
            // Go: `pkg.Fn` / `x.field` are both selector_expression → trailing field.
            Go => (n.kind() == "selector_expression").then(|| n.child_by_field_name("field")).flatten(),
            // Java: `obj.m()` puts the method name in the invocation itself; a plain
            // `a.b` value access is field_access.
            Java => match n.kind() {
                "field_access" => n.child_by_field_name("field"),
                "method_invocation" => n.child_by_field_name("name"),
                "scoped_identifier" | "scoped_type_identifier" => n.child_by_field_name("name"),
                _ => None,
            },
            // Ruby: `obj.meth` (call) and `A::B` (scope_resolution).
            Ruby => match n.kind() {
                "call" => n.child_by_field_name("method"),
                "scope_resolution" => n.child_by_field_name("name"),
                _ => None,
            },
            Cs => match n.kind() {
                "member_access_expression" => n.child_by_field_name("name"),
                "qualified_name" => n.child_by_field_name("name"),
                _ => None,
            },
            // tree-sitter-kotlin names no fields at all, so the trailing name is reached
            // by kind: `x.f` is (navigation_expression … (navigation_suffix (simple_identifier)))
            // and the left-hand side of `obj.field = v` wears the same suffix inside a
            // directly_assignable_expression — which is what makes `writes` name the
            // FIELD there rather than the receiver.
            Kt => match n.kind() {
                "navigation_expression" | "directly_assignable_expression" => {
                    named_of_kind(n, "navigation_suffix").and_then(|s| named_of_kind(s, "simple_identifier"))
                }
                "navigation_suffix" => named_of_kind(n, "simple_identifier"),
                _ => None,
            },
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
                | "directly_assignable_expression" // Kotlin `x = …`, `xs[i] = …`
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
            Py => matches!(kind, "function_definition" | "lambda"),
            Go => matches!(kind, "function_declaration" | "method_declaration" | "func_literal"),
            Java => matches!(kind, "method_declaration" | "constructor_declaration" | "lambda_expression"),
            Ruby => matches!(kind, "method" | "singleton_method" | "block" | "do_block"),
            Cs => matches!(
                kind,
                "method_declaration"
                    | "constructor_declaration"
                    | "local_function_statement"
                    | "lambda_expression"
            ),
            // A Kotlin property accessor is a scope of its own, and so is the trailing
            // lambda that carries most of the language's control flow.
            Kt => matches!(
                kind,
                "function_declaration"
                    | "secondary_constructor"
                    | "anonymous_function"
                    | "lambda_literal"
                    | "getter"
                    | "setter"
            ),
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
            // Python class bodies hold statements; a member is a def or an assignment.
            Py => matches!(kind, "function_definition" | "decorated_definition" | "expression_statement"),
            Go => matches!(kind, "field_declaration" | "method_spec" | "method_elem"),
            Java => matches!(
                kind,
                "method_declaration"
                    | "constructor_declaration"
                    | "field_declaration"
                    | "enum_constant"
                    | "constant_declaration"
            ),
            Ruby => matches!(kind, "method" | "singleton_method" | "assignment" | "call"),
            Cs => matches!(
                kind,
                "method_declaration"
                    | "constructor_declaration"
                    | "property_declaration"
                    | "field_declaration"
                    | "event_field_declaration"
                    | "enum_member_declaration"
            ),
            Kt => matches!(
                kind,
                "function_declaration"
                    | "property_declaration"
                    | "secondary_constructor"
                    | "companion_object"
                    | "object_declaration"
                    | "class_declaration"
                    | "type_alias"
                    | "enum_entry"
            ),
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
            Py => {
                if p.kind() == "call" && is("function") {
                    return true;
                }
                // `obj.method()` — the name is the attribute of a called attribute node.
                p.kind() == "attribute"
                    && p.child_by_field_name("attribute").map(|c| c.id()) == Some(n.id())
                    && p.parent().map(|gp| {
                        gp.kind() == "call"
                            && gp.child_by_field_name("function").map(|c| c.id()) == Some(p.id())
                    }).unwrap_or(false)
            }
            Go => {
                if p.kind() == "call_expression" && is("function") {
                    return true;
                }
                p.kind() == "selector_expression"
                    && p.child_by_field_name("field").map(|c| c.id()) == Some(n.id())
                    && p.parent().map(|gp| {
                        gp.kind() == "call_expression"
                            && gp.child_by_field_name("function").map(|c| c.id()) == Some(p.id())
                    }).unwrap_or(false)
            }
            // Java and C# name the callee INSIDE the call node, so one check covers it.
            Java => {
                (p.kind() == "method_invocation" && is("name"))
                    || (p.kind() == "object_creation_expression" && is("type"))
            }
            Ruby => p.kind() == "call" && is("method"),
            Cs => {
                if p.kind() == "invocation_expression" && is("function") {
                    return true;
                }
                if p.kind() == "object_creation_expression" && is("type") {
                    return true;
                }
                p.kind() == "member_access_expression"
                    && p.child_by_field_name("name").map(|c| c.id()) == Some(n.id())
                    && p.parent().map(|gp| {
                        gp.kind() == "invocation_expression"
                            && gp.child_by_field_name("function").map(|c| c.id()) == Some(p.id())
                    }).unwrap_or(false)
            }
            // Kotlin has no fields: the callee is simply the FIRST named child of the
            // call, and `x.f()` puts the name one level down, in the navigation_suffix of
            // that first child. `Base()` in a delegation or an annotation is a
            // constructor_invocation, which is a call edge like any other.
            Kt => {
                let first_is = |c: Node, want: Node| c.named_child(0).map(|k| k.id()) == Some(want.id());
                if p.kind() == "call_expression" && first_is(p, n) {
                    return true;
                }
                if p.kind() == "navigation_suffix" {
                    if let Some(nav) = p.parent().filter(|g| g.kind() == "navigation_expression") {
                        if let Some(call) = nav.parent() {
                            return call.kind() == "call_expression" && first_is(call, nav);
                        }
                    }
                    return false;
                }
                p.kind() == "user_type" && p.parent().map(|g| g.kind() == "constructor_invocation").unwrap_or(false)
            }
        }
    }
}

// ── comment / attribute node kinds (grammar-independent) ────────────────────

/// Is `kind` a comment node? Grammars disagree on the name: C/C++/JS/TS/PHP emit
/// `comment`, tree-sitter-rust splits it into `line_comment` / `block_comment`. Without
/// the Rust names, every `///` doc block in a Rust file is invisible.
pub fn is_comment_kind(kind: &str) -> bool {
    matches!(kind, "comment" | "line_comment" | "block_comment" | "multiline_comment")
}

/// First named child of `n` with kind `k`. The escape hatch for a grammar that names no
/// fields (tree-sitter-kotlin names none at all), where a child can only be reached by
/// its kind — `child_by_field_name` returns None for every field there.
fn named_of_kind<'a>(n: Node<'a>, k: &str) -> Option<Node<'a>> {
    (0..n.named_child_count()).filter_map(|i| n.named_child(i)).find(|c| c.kind() == k)
}

/// Is `kind` an annotation that sits BETWEEN a doc block and the item it documents
/// (`#[derive(…)]`, `@Override`, a TS decorator)? Stepped over when walking up to the
/// doc, otherwise an attributed item reads as undocumented.
pub fn is_attr_kind(kind: &str) -> bool {
    matches!(
        kind,
        "attribute_item"
            | "inner_attribute_item"
            | "attribute"
            | "decorator"
            | "attribute_list"
            | "annotation"          // Java @Override
            | "marker_annotation"   // Java @Deprecated
            | "modifiers"           // Java: annotations live inside the modifier list
    )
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

// ── Python (tree-sitter-python) ─────────────────────────────────────────────
// Indentation-scoped, so a class body is a `block`, not a brace list. Module- and
// class-level assignments are symbols (constants, class attributes); locals are not,
// which is why the assignment patterns are anchored to `module` / `class_definition`
// instead of matching every `=` in the tree.

const DEFS_PY: &str = r#"
    (function_definition name: (identifier) @decl) @fn
    (class_definition name: (identifier) @decl) @agg
    (module (expression_statement (assignment left: (identifier) @decl right: (lambda)))) @fn
"#;
const REFS_PY: &str = r#"
    (identifier) @id
    (string_content) @str
"#;
const CALLS_PY: &str = r#"(call function: (_) @fn arguments: (argument_list) @args) @call"#;
const WRITES_PY: &str = r#"
    (assignment left: (_) @lhs) @w
    (augmented_assignment left: (_) @lhs) @w
"#;
const MEMBERS_PY: &str = r#"
    (class_definition name: (identifier) @n body: (block) @body)
"#;
const SYMBOLS_PY: &str = r#"
    (function_definition name: (identifier) @decl) @fn
    (class_definition name: (identifier) @decl) @class
    (module (expression_statement (assignment left: (identifier) @decl))) @const
    (class_definition body: (block (expression_statement (assignment left: (identifier) @decl)))) @field
"#;

// ── Go (tree-sitter-go) ─────────────────────────────────────────────────────
// Methods hang their name off `field_identifier`; `a.B()` resolves through
// `selector_expression`, which `member_field` maps to the trailing field.

const DEFS_GO: &str = r#"
    (function_declaration name: (identifier) @decl) @fn
    (method_declaration name: (field_identifier) @decl) @fn
    (type_declaration (type_spec name: (type_identifier) @decl)) @agg
    (const_spec name: (identifier) @decl) @const
"#;
const REFS_GO: &str = r#"
    (identifier) @id
    (field_identifier) @id
    (type_identifier) @id
    (package_identifier) @id
"#;
const CALLS_GO: &str = r#"(call_expression function: (_) @fn arguments: (argument_list) @args) @call"#;
const WRITES_GO: &str = r#"
    (assignment_statement left: (expression_list (_) @lhs)) @w
    (short_var_declaration left: (expression_list (_) @lhs)) @w
    (var_spec name: (identifier) @lhs) @w
    (const_spec name: (identifier) @lhs) @w
    (inc_statement (_) @lhs) @w
    (dec_statement (_) @lhs) @w
"#;
const MEMBERS_GO: &str = r#"
    (type_declaration (type_spec name: (type_identifier) @n type: (struct_type (field_declaration_list) @body)))
    (type_declaration (type_spec name: (type_identifier) @n type: (interface_type) @body))
"#;
const SYMBOLS_GO: &str = r#"
    (function_declaration name: (identifier) @decl) @fn
    (method_declaration name: (field_identifier) @decl) @fn
    (type_declaration (type_spec name: (type_identifier) @decl)) @struct
    (const_spec name: (identifier) @decl) @const
    (var_spec name: (identifier) @decl) @const
    (field_declaration name: (field_identifier) @decl) @field
"#;

// ── Java (tree-sitter-java) ─────────────────────────────────────────────────

const DEFS_JAVA: &str = r#"
    (method_declaration name: (identifier) @decl) @fn
    (constructor_declaration name: (identifier) @decl) @fn
    (class_declaration name: (identifier) @decl) @agg
    (interface_declaration name: (identifier) @decl) @agg
    (enum_declaration name: (identifier) @decl) @agg
    (record_declaration name: (identifier) @decl) @agg
    (annotation_type_declaration name: (identifier) @decl) @agg
"#;
const REFS_JAVA: &str = r#"
    (identifier) @id
    (type_identifier) @id
"#;
const CALLS_JAVA: &str = r#"
    (method_invocation name: (identifier) @fn arguments: (argument_list) @args) @call
    (object_creation_expression type: (type_identifier) @fn arguments: (argument_list) @args) @call
"#;
const WRITES_JAVA: &str = r#"
    (assignment_expression left: (_) @lhs) @w
    (update_expression (_) @lhs) @w
    (variable_declarator name: (identifier) @lhs) @w
"#;
const MEMBERS_JAVA: &str = r#"
    (class_declaration name: (identifier) @n body: (class_body) @body)
    (interface_declaration name: (identifier) @n body: (interface_body) @body)
    (enum_declaration name: (identifier) @n body: (enum_body) @body)
    (record_declaration name: (identifier) @n body: (class_body) @body)
"#;
const SYMBOLS_JAVA: &str = r#"
    (method_declaration name: (identifier) @decl) @fn
    (constructor_declaration name: (identifier) @decl) @fn
    (class_declaration name: (identifier) @decl) @class
    (interface_declaration name: (identifier) @decl) @interface
    (enum_declaration name: (identifier) @decl) @enum
    (record_declaration name: (identifier) @decl) @class
    (field_declaration declarator: (variable_declarator name: (identifier) @decl)) @field
    (enum_constant name: (identifier) @decl) @enumconst
"#;

// ── Ruby (tree-sitter-ruby) ─────────────────────────────────────────────────
// Calls are frequently parenthesis-free, so the call pattern must NOT require an
// argument list — `@args` is optional and only `--arg` filtering depends on it.
// Symbols and strings are captured as refs because Ruby's dispatch idiom is a symbol
// (`send :run`, `before_action :auth`, `alias_method :a, :b`).

const DEFS_RUBY: &str = r#"
    (method name: (_) @decl) @fn
    (singleton_method name: (_) @decl) @fn
    (class name: (constant) @decl) @agg
    (module name: (constant) @decl) @agg
"#;
const REFS_RUBY: &str = r#"
    (identifier) @id
    (constant) @id
    (simple_symbol) @str
    (string_content) @str
"#;
const CALLS_RUBY: &str = r#"(call method: (_) @fn) @call"#;
const WRITES_RUBY: &str = r#"
    (assignment left: (_) @lhs) @w
    (operator_assignment left: (_) @lhs) @w
"#;
const MEMBERS_RUBY: &str = r#"
    (class name: (constant) @n body: (body_statement) @body)
    (module name: (constant) @n body: (body_statement) @body)
"#;
const SYMBOLS_RUBY: &str = r#"
    (method name: (_) @decl) @fn
    (singleton_method name: (_) @decl) @fn
    (class name: (constant) @decl) @class
    (module name: (constant) @decl) @namespace
    (assignment left: (constant) @decl) @const
"#;

// ── C# (tree-sitter-c-sharp) ────────────────────────────────────────────────

const DEFS_CS: &str = r#"
    (method_declaration name: (identifier) @decl) @fn
    (local_function_statement name: (identifier) @decl) @fn
    (constructor_declaration name: (identifier) @decl) @fn
    (class_declaration name: (identifier) @decl) @agg
    (struct_declaration name: (identifier) @decl) @agg
    (interface_declaration name: (identifier) @decl) @agg
    (enum_declaration name: (identifier) @decl) @agg
    (record_declaration name: (identifier) @decl) @agg
    (delegate_declaration name: (identifier) @decl) @td
    (namespace_declaration name: (identifier) @decl) @agg
"#;
const REFS_CS: &str = r#"(identifier) @id"#;
const CALLS_CS: &str = r#"
    (invocation_expression function: (_) @fn arguments: (argument_list) @args) @call
    (object_creation_expression type: (identifier) @fn arguments: (argument_list) @args) @call
"#;
const WRITES_CS: &str = r#"
    (assignment_expression left: (_) @lhs) @w
    (variable_declarator (identifier) @lhs) @w
    (postfix_unary_expression (_) @lhs) @w
    (prefix_unary_expression (_) @lhs) @w
"#;
const MEMBERS_CS: &str = r#"
    (class_declaration name: (identifier) @n body: (declaration_list) @body)
    (struct_declaration name: (identifier) @n body: (declaration_list) @body)
    (interface_declaration name: (identifier) @n body: (declaration_list) @body)
    (record_declaration name: (identifier) @n body: (declaration_list) @body)
    (enum_declaration name: (identifier) @n body: (enum_member_declaration_list) @body)
"#;
const SYMBOLS_CS: &str = r#"
    (method_declaration name: (identifier) @decl) @fn
    (local_function_statement name: (identifier) @decl) @fn
    (constructor_declaration name: (identifier) @decl) @fn
    (class_declaration name: (identifier) @decl) @class
    (struct_declaration name: (identifier) @decl) @struct
    (interface_declaration name: (identifier) @decl) @interface
    (enum_declaration name: (identifier) @decl) @enum
    (record_declaration name: (identifier) @decl) @class
    (delegate_declaration name: (identifier) @decl) @typedef
    (namespace_declaration name: (identifier) @decl) @namespace
    (property_declaration name: (identifier) @decl) @field
    (field_declaration (variable_declaration (variable_declarator (identifier) @decl))) @field
    (enum_member_declaration name: (identifier) @decl) @enumconst
"#;

// ── Kotlin (tree-sitter-kotlin) ─────────────────────────────────────────────
// This grammar names NO fields, so every pattern here addresses children positionally or
// by kind, and `member_field` walks by kind too. Two shapes carry most of it: a
// declaration's own name is its first `simple_identifier` / `type_identifier` child, and
// a call is `(call_expression <callee> (call_suffix …))`.
//
// `interface`, `data class`, `enum class` and `annotation class` all parse as
// `class_declaration` — one pattern covers the lot. A `val`/`var` is a
// `property_declaration`, which is also how a LOCAL is spelled, so the ones that are
// symbols are anchored to `source_file` / `class_body` / `enum_class_body` rather than
// matched everywhere — the same rule the Python pack uses for module-level assignments.

const DEFS_KT: &str = r#"
    (function_declaration (simple_identifier) @decl) @fn
    (class_declaration (type_identifier) @decl) @agg
    (object_declaration (type_identifier) @decl) @agg
    (companion_object (type_identifier) @decl) @agg
    (type_alias (type_identifier) @decl) @td
    (property_declaration (variable_declaration (simple_identifier) @decl) (lambda_literal)) @fn
    (property_declaration (variable_declaration (simple_identifier) @decl) (anonymous_function)) @fn
    (source_file (property_declaration (variable_declaration (simple_identifier) @decl)) @const)
    (class_body (property_declaration (variable_declaration (simple_identifier) @decl)) @const)
    (enum_class_body (property_declaration (variable_declaration (simple_identifier) @decl)) @const)
"#;
const REFS_KT: &str = r#"
    (simple_identifier) @id
    (type_identifier) @id
"#;
// The callee is the first named child; `call_suffix` holds the argument list AND the
// trailing lambda, which is the right span for `--arg` in a language where the most
// interesting argument is usually the block.
const CALLS_KT: &str = r#"
    (call_expression . (_) @fn (call_suffix) @args) @call
    (constructor_invocation (user_type (type_identifier) @fn) (value_arguments) @args) @call
"#;
const WRITES_KT: &str = r#"
    (assignment . (_) @lhs) @w
    (property_declaration (variable_declaration (simple_identifier) @lhs)) @w
"#;
const MEMBERS_KT: &str = r#"
    (class_declaration (type_identifier) @n (class_body) @body)
    (class_declaration (type_identifier) @n (enum_class_body) @body)
    (object_declaration (type_identifier) @n (class_body) @body)
"#;
const SYMBOLS_KT: &str = r#"
    (function_declaration (simple_identifier) @decl) @fn
    (class_declaration (type_identifier) @decl) @class
    (object_declaration (type_identifier) @decl) @class
    (companion_object (type_identifier) @decl) @class
    (type_alias (type_identifier) @decl) @typedef
    (class_parameter (simple_identifier) @decl) @field
    (enum_entry (simple_identifier) @decl) @enumconst
    (class_body (property_declaration (variable_declaration (simple_identifier) @decl)) @field)
    (enum_class_body (property_declaration (variable_declaration (simple_identifier) @decl)) @field)
    (source_file (property_declaration (variable_declaration (simple_identifier) @decl)) @const)
"#;
