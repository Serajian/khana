//! Colours code and lists the functions and types in it.

use std::ops::Range;
use std::sync::OnceLock;

use tree_sitter::{Language, Parser, Query, QueryCursor, StreamingIterator};
use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};

use super::sql;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Bash,
    Css,
    Go,
    Hcl,
    Html,
    JavaScript,
    Json,
    Kotlin,
    Markdown,
    Proto,
    Python,
    Rust,
    Sql,
    Toml,
    Tsx,
    TypeScript,
    Yaml,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Keyword,
    String,
    Function,
    Type,
    Comment,
}

/// Coloured parts of a text. They are in order and never overlap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub role: Role,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymbolKind {
    Function,
    Type,
    Value,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    pub line: usize,
}

impl Lang {
    pub fn of(path: &str) -> Option<Lang> {
        let name = path.rsplit('/').next()?.to_ascii_lowercase();
        Some(match name.rsplit_once('.')?.1 {
            "sh" | "bash" | "zsh" | "bashrc" | "zshrc" | "zprofile" | "bash_profile" | "profile" => {
                Lang::Bash
            }
            "css" => Lang::Css,
            "go" => Lang::Go,
            "tf" | "tfvars" | "hcl" => Lang::Hcl,
            "html" | "htm" => Lang::Html,
            "js" | "mjs" | "cjs" | "jsx" => Lang::JavaScript,
            "json" | "jsonc" | "webmanifest" => Lang::Json,
            "kt" | "kts" => Lang::Kotlin,
            "md" | "mdx" | "markdown" => Lang::Markdown,
            "proto" => Lang::Proto,
            "py" | "pyi" => Lang::Python,
            "rs" => Lang::Rust,
            "sql" => Lang::Sql,
            "toml" => Lang::Toml,
            "tsx" => Lang::Tsx,
            "ts" | "mts" | "cts" => Lang::TypeScript,
            "yml" | "yaml" => Lang::Yaml,
            _ => return None,
        })
    }

    /// The language of a code block inside another file.
    fn named(name: &str) -> Option<Lang> {
        Some(match name.to_ascii_lowercase().as_str() {
            "shell" | "console" => Lang::Bash,
            "golang" => Lang::Go,
            "terraform" => Lang::Hcl,
            "javascript" => Lang::JavaScript,
            "kotlin" => Lang::Kotlin,
            "protobuf" => Lang::Proto,
            "python" => Lang::Python,
            "rust" => Lang::Rust,
            "typescript" => Lang::TypeScript,
            name => return Lang::of(&format!(".{name}")),
        })
    }

    /// SQL has none, see [`sql`].
    fn grammar(self) -> Option<Language> {
        let grammar = match self {
            Lang::Bash => tree_sitter_bash::LANGUAGE,
            Lang::Css => tree_sitter_css::LANGUAGE,
            Lang::Go => tree_sitter_go::LANGUAGE,
            Lang::Hcl => tree_sitter_hcl::LANGUAGE,
            Lang::Html => tree_sitter_html::LANGUAGE,
            Lang::JavaScript => tree_sitter_javascript::LANGUAGE,
            Lang::Json => tree_sitter_json::LANGUAGE,
            Lang::Kotlin => tree_sitter_kotlin_ng::LANGUAGE,
            Lang::Markdown => tree_sitter_md::LANGUAGE,
            Lang::Proto => tree_sitter_proto::LANGUAGE,
            Lang::Python => tree_sitter_python::LANGUAGE,
            Lang::Rust => tree_sitter_rust::LANGUAGE,
            Lang::Sql => return None,
            Lang::Toml => tree_sitter_toml_ng::LANGUAGE,
            Lang::Tsx => tree_sitter_typescript::LANGUAGE_TSX,
            Lang::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
            Lang::Yaml => tree_sitter_yaml::LANGUAGE,
        };
        Some(grammar.into())
    }

    /// The highlight and injection queries. When two patterns match the same
    /// text, the last one wins. The grammars do not all expect that.
    fn queries(self) -> (String, String) {
        let js = tree_sitter_javascript::HIGHLIGHT_QUERY;
        let jsx = tree_sitter_javascript::JSX_HIGHLIGHT_QUERY;
        let ts = tree_sitter_typescript::HIGHLIGHTS_QUERY;
        let (highlights, injections): (String, &str) = match self {
            Lang::Bash => (tree_sitter_bash::HIGHLIGHT_QUERY.into(), ""),
            Lang::Css => (tree_sitter_css::HIGHLIGHTS_QUERY.into(), ""),
            Lang::Go => {
                let query = tree_sitter_go::HIGHLIGHTS_QUERY;
                (query.replace("(identifier) @variable", "").replace("(field_identifier) @property", ""), "")
            }
            Lang::Hcl => (HCL.into(), ""),
            Lang::Html => (tree_sitter_html::HIGHLIGHTS_QUERY.into(), tree_sitter_html::INJECTIONS_QUERY),
            Lang::JavaScript => (format!("{js}\n{jsx}"), ""),
            Lang::Json => {
                (format!("{}\n(pair key: (_) @string.special.key)", tree_sitter_json::HIGHLIGHTS_QUERY), "")
            }
            Lang::Kotlin => (KOTLIN.into(), ""),
            Lang::Markdown => {
                // Code blocks keep the colours of their own language.
                let query = tree_sitter_md::HIGHLIGHT_QUERY_BLOCK
                    .replace("(code_fence_content) @none", "")
                    .replace("(fenced_code_block)\n", "");
                return (
                    query,
                    tree_sitter_md::INJECTION_QUERY_BLOCK.replace(
                        "\"markdown_inline\")",
                        "\"markdown_inline\") (#set! injection.include-children)",
                    ),
                );
            }
            Lang::Proto => (tree_sitter_proto::HIGHLIGHTS_QUERY.replace("@spell", ""), ""),
            Lang::Python => (tree_sitter_python::HIGHLIGHTS_QUERY.into(), ""),
            Lang::Rust => (tree_sitter_rust::HIGHLIGHTS_QUERY.into(), ""),
            Lang::Sql => (String::new(), ""),
            Lang::Toml => (tree_sitter_toml_ng::HIGHLIGHTS_QUERY.into(), ""),
            Lang::Tsx => (format!("{js}\n{jsx}\n{ts}"), ""),
            Lang::TypeScript => (format!("{js}\n{ts}"), ""),
            Lang::Yaml => (tree_sitter_yaml::HIGHLIGHTS_QUERY.into(), ""),
        };
        (highlights, injections.to_string())
    }

    /// Captures `@f` functions, `@t` types and `@v` values by their names.
    fn outline(self) -> &'static str {
        match self {
            Lang::Bash => "(function_definition name: (word) @f)",
            Lang::Css => "(rule_set (selectors) @t)",
            Lang::Go => {
                "(function_declaration name: (identifier) @f)
                 (method_declaration name: (field_identifier) @f)
                 (type_spec name: (type_identifier) @t)
                 (source_file (const_declaration (const_spec name: (identifier) @v)))
                 (source_file (var_declaration (var_spec name: (identifier) @v)))"
            }
            Lang::Hcl => "(config_file (body (block) @t))",
            Lang::JavaScript => {
                "(function_declaration name: (identifier) @f)
                 (generator_function_declaration name: (identifier) @f)
                 (method_definition name: (_) @f)
                 (class_declaration name: (identifier) @t)
                 (program (lexical_declaration (variable_declarator name: (identifier) @f value: (arrow_function))))
                 (program (export_statement (lexical_declaration (variable_declarator name: (identifier) @f value: (arrow_function)))))
                 (program (lexical_declaration (variable_declarator name: (identifier) @v)))
                 (program (export_statement (lexical_declaration (variable_declarator name: (identifier) @v))))"
            }
            Lang::Tsx | Lang::TypeScript => {
                "(function_declaration name: (identifier) @f)
                 (generator_function_declaration name: (identifier) @f)
                 (function_signature name: (identifier) @f)
                 (method_definition name: (_) @f)
                 (class_declaration name: (type_identifier) @t)
                 (abstract_class_declaration name: (type_identifier) @t)
                 (interface_declaration name: (type_identifier) @t)
                 (type_alias_declaration name: (type_identifier) @t)
                 (enum_declaration name: (identifier) @t)
                 (program (lexical_declaration (variable_declarator name: (identifier) @f value: (arrow_function))))
                 (program (export_statement (lexical_declaration (variable_declarator name: (identifier) @f value: (arrow_function)))))
                 (program (lexical_declaration (variable_declarator name: (identifier) @v)))
                 (program (export_statement (lexical_declaration (variable_declarator name: (identifier) @v))))"
            }
            Lang::Kotlin => {
                "(function_declaration name: (identifier) @f)
                 (class_declaration name: (identifier) @t)
                 (object_declaration name: (identifier) @t)
                 (type_alias type: (identifier) @t)
                 (source_file (property_declaration (variable_declaration (identifier) @v)))"
            }
            Lang::Markdown => "(atx_heading heading_content: (_) @t) (setext_heading heading_content: (_) @t)",
            Lang::Proto => {
                "(message_name (identifier) @t)
                 (enum_name (identifier) @t)
                 (service_name (identifier) @t)
                 (rpc_name (identifier) @f)"
            }
            Lang::Python => {
                "(function_definition name: (identifier) @f)
                 (class_definition name: (identifier) @t)
                 (module (expression_statement (assignment left: (identifier) @v)))"
            }
            Lang::Rust => {
                "(function_item name: (identifier) @f)
                 (function_signature_item name: (identifier) @f)
                 (macro_definition name: (identifier) @f)
                 (struct_item name: (type_identifier) @t)
                 (enum_item name: (type_identifier) @t)
                 (union_item name: (type_identifier) @t)
                 (trait_item name: (type_identifier) @t)
                 (type_item name: (type_identifier) @t)
                 (mod_item name: (identifier) @v)
                 (const_item name: (identifier) @v)
                 (static_item name: (identifier) @v)"
            }
            Lang::Html | Lang::Json | Lang::Sql | Lang::Toml | Lang::Yaml => "",
        }
    }
}

const KOTLIN: &str = r#"
[(line_comment) (block_comment)] @comment
[(string_literal) (multiline_string_literal) (character_literal)] @string
(interpolation) @embedded
(annotation) @type
(user_type (identifier) @type)
(class_declaration name: (identifier) @type)
(object_declaration name: (identifier) @type)
(function_declaration name: (identifier) @function)
(call_expression . (identifier) @function)
(call_expression . (navigation_expression (identifier) @function .))
[
  "abstract" "actual" "annotation" "as" "as?" "by" "catch" "class" "companion" "const" "constructor"
  "crossinline" "data" "do" "dynamic" "else" "enum" "expect" "external" "final" "finally" "for" "fun"
  "get" "if" "import" "in" "infix" "init" "inline" "inner" "interface" "internal" "is" "lateinit"
  "noinline" "object" "open" "operator" "out" "override" "package" "private" "protected" "public"
  "return" "sealed" "set" "super" "suspend" "tailrec" "this" "throw" "try" "typealias" "val" "value"
  "var" "vararg" "when" "where" "while" "!in" "!is"
] @keyword
((identifier) @keyword (#match? @keyword "^(true|false|null)$"))
"#;

const HCL: &str = r#"
(comment) @comment
[(string_lit) (quoted_template) (heredoc_template)] @string
(template_interpolation) @embedded
(block . (identifier) @keyword)
(attribute (identifier) @property)
(function_call (identifier) @function)
[(bool_lit) (null_lit)] @keyword
["for" "in" "if" "else" "endif" "endfor"] @keyword
"#;

/// Capture names of the grammars and what they look like here. `None` puts
/// the plain text colour back, for code inside a string.
const ROLES: &[(&str, Option<Role>)] = &[
    ("attribute", Some(Role::Type)),
    ("boolean", Some(Role::Keyword)),
    ("charset", Some(Role::Keyword)),
    ("comment", Some(Role::Comment)),
    ("conditional", Some(Role::Keyword)),
    ("constant.builtin", Some(Role::Keyword)),
    ("constructor", Some(Role::Type)),
    ("embedded", None),
    ("escape", Some(Role::String)),
    ("function", Some(Role::Function)),
    ("import", Some(Role::Keyword)),
    ("keyframes", Some(Role::Keyword)),
    ("keyword", Some(Role::Keyword)),
    ("media", Some(Role::Keyword)),
    ("none", None),
    ("storageclass", Some(Role::Keyword)),
    ("string", Some(Role::String)),
    ("string.special.key", Some(Role::Function)),
    ("supports", Some(Role::Keyword)),
    ("tag", Some(Role::Keyword)),
    ("text.literal", Some(Role::String)),
    ("text.reference", Some(Role::Function)),
    ("text.title", Some(Role::Keyword)),
    ("text.uri", Some(Role::Function)),
    ("type", Some(Role::Type)),
    ("type.qualifier", Some(Role::Keyword)),
    ("variable.builtin", Some(Role::Keyword)),
    // Keys are the only names in these languages. Elsewhere they stay plain.
    ("property", Some(Role::Function)),
];

fn configure(
    language: Language,
    name: &str,
    highlights: &str,
    injections: &str,
    keys: bool,
) -> HighlightConfiguration {
    let mut config = HighlightConfiguration::new(language, name, highlights, injections, "")
        .unwrap_or_else(|error| panic!("the queries for {name} are broken: {error}"));
    let names: Vec<&str> = ROLES.iter().map(|(name, _)| *name).collect();
    config.configure(if keys { &names } else { &names[..names.len() - 1] });
    config
}

/// Queries take a while to compile, so every language is prepared once, when
/// the first file needs it.
fn config(lang: Lang) -> Option<&'static HighlightConfiguration> {
    static CONFIGS: [OnceLock<Option<HighlightConfiguration>>; 17] = [const { OnceLock::new() }; 17];
    let config = CONFIGS[lang as usize].get_or_init(|| {
        let grammar = lang.grammar()?;
        let (highlights, injections) = lang.queries();
        let keys = matches!(lang, Lang::Css | Lang::Hcl | Lang::Json | Lang::Toml | Lang::Yaml);
        Some(configure(grammar, &format!("{lang:?}"), &highlights, &injections, keys))
    });
    config.as_ref()
}

fn markdown_inline() -> &'static HighlightConfiguration {
    static CONFIG: OnceLock<HighlightConfiguration> = OnceLock::new();
    CONFIG.get_or_init(|| {
        let language = tree_sitter_md::INLINE_LANGUAGE.into();
        configure(language, "markdown_inline", tree_sitter_md::HIGHLIGHT_QUERY_INLINE, "", false)
    })
}

pub fn highlight(lang: Lang, text: &str) -> Vec<Span> {
    let Some(own) = config(lang) else { return sql::highlight(text) };
    let mut highlighter = Highlighter::new();
    let events = highlighter.highlight(own, text.as_bytes(), None, None, |name| match name {
        "markdown_inline" => Some(markdown_inline()),
        name => Lang::named(name).and_then(config),
    });
    let Ok(events) = events else { return Vec::new() };
    let mut spans: Vec<Span> = Vec::new();
    let mut open: Vec<Option<Role>> = Vec::new();
    for event in events {
        match event {
            Ok(HighlightEvent::HighlightStart(highlight)) => open.push(ROLES[highlight.0].1),
            Ok(HighlightEvent::HighlightEnd) => {
                open.pop();
            }
            Ok(HighlightEvent::Source { start, end }) => {
                let Some(Some(role)) = open.last().copied() else { continue };
                match spans.last_mut() {
                    Some(last) if last.role == role && last.range.end == start => last.range.end = end,
                    _ => spans.push(Span { range: start..end, role }),
                }
            }
            Err(_) => break,
        }
    }
    if lang == Lang::Markdown {
        spans.extend(sql_blocks(text));
        spans.sort_by_key(|span| span.range.start);
    }
    spans
}

/// The colours of the SQL blocks in a Markdown file. SQL has no grammar that the highlighter could use there.
fn sql_blocks(text: &str) -> Vec<Span> {
    static BLOCKS: OnceLock<Query> = OnceLock::new();
    let grammar: Language = tree_sitter_md::LANGUAGE.into();
    let query = BLOCKS.get_or_init(|| {
        let blocks = "(fenced_code_block (info_string (language) @name) (code_fence_content) @code)";
        Query::new(&grammar, blocks)
            .unwrap_or_else(|error| panic!("the query for code blocks is broken: {error}"))
    });
    let mut parser = Parser::new();
    if parser.set_language(&grammar).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(text, None) else { return Vec::new() };
    let mut spans = Vec::new();
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(query, tree.root_node(), text.as_bytes());
    while let Some(block) = matches.next() {
        let [name, code] = block.captures() else { continue };
        if Lang::named(&text[name.node.byte_range()]) != Some(Lang::Sql) {
            continue;
        }
        let (start, end) = (code.node.start_byte(), code.node.end_byte());
        // In a quote or a list every line starts with a mark that is not SQL.
        let marks: Vec<_> = (code.node.children(&mut code.node.walk()))
            .filter(|part| part.kind() == "block_continuation" && !part.byte_range().is_empty())
            .map(|mark| mark.byte_range())
            .collect();
        let mut sql = text[start..end].to_string();
        for mark in &marks {
            sql.replace_range(mark.start - start..mark.end - start, &" ".repeat(mark.len()));
        }
        for Span { range, role } in sql::highlight(&sql) {
            let (mut from, to) = (range.start + start, range.end + start);
            for mark in &marks {
                if mark.end <= from || to <= mark.start {
                    continue;
                }
                if from < mark.start {
                    spans.push(Span { range: from..mark.start, role });
                }
                from = mark.end;
            }
            if from < to {
                spans.push(Span { range: from..to, role });
            }
        }
    }
    spans
}

/// Moves the colours of `old` to where their words are in `new`, until `new` is coloured itself. What is
/// written at the end of a word looks like the word.
pub fn shift(spans: &mut Vec<Span>, old: &str, new: &str) {
    let alike = |pair: &(u8, u8)| pair.0 == pair.1;
    let front = old.bytes().zip(new.bytes()).take_while(alike).count();
    let most = old.len().min(new.len()) - front;
    let back = old.bytes().rev().zip(new.bytes().rev()).take(most).take_while(alike).count();
    // `old[start..gone]` has become `new[start..end]`.
    let start = new.floor_char_boundary(front);
    let end = new.ceil_char_boundary(new.len() - back);
    let gone = old.len() - (new.len() - end);
    for Span { range, .. } in spans.iter_mut() {
        range.start = match range.start {
            at if at >= gone => at - gone + end,
            at if at > start => end,
            at => at,
        };
        range.end = match range.end {
            at if at >= gone => at - gone + end,
            at => at.min(start),
        };
    }
    spans.retain(|span| !span.range.is_empty());
}

pub fn symbols(lang: Lang, text: &str) -> Vec<Symbol> {
    let Some(grammar) = lang.grammar() else { return sql::symbols(text) };
    static OUTLINES: [OnceLock<Query>; 17] = [const { OnceLock::new() }; 17];
    let query = OUTLINES[lang as usize].get_or_init(|| {
        Query::new(&grammar, lang.outline())
            .unwrap_or_else(|error| panic!("the outline of {lang:?} is broken: {error}"))
    });
    let mut parser = Parser::new();
    if query.pattern_count() == 0 || parser.set_language(&grammar).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(text, None) else { return Vec::new() };
    let mut found: Vec<(usize, usize, Symbol)> = Vec::new();
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(query, tree.root_node(), text.as_bytes());
    while let Some(found_match) = matches.next() {
        for capture in found_match.captures() {
            let node = capture.node;
            let name = text[node.byte_range()].lines().next().unwrap_or_default();
            let kind = match query.capture_names()[capture.index as usize] {
                "f" => SymbolKind::Function,
                "t" => SymbolKind::Type,
                _ => SymbolKind::Value,
            };
            let symbol = Symbol {
                name: name.trim_end_matches('{').trim().to_string(),
                kind,
                line: node.start_position().row,
            };
            found.push((node.start_byte(), found_match.pattern_index, symbol));
        }
    }
    // A function kept in a constant matches twice. The first pattern knows better.
    found.sort_by_key(|(start, pattern, _)| (*start, *pattern));
    found.dedup_by_key(|(start, _, _)| *start);
    found.into_iter().map(|(_, _, symbol)| symbol).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn role(lang: Lang, text: &str, word: &str) -> Option<Role> {
        let at = text.find(word).unwrap();
        (highlight(lang, text).into_iter())
            .find(|span| span.range.start <= at && at + word.len() <= span.range.end)
            .map(|span| span.role)
    }

    #[test]
    fn colours_follow_an_edit() {
        let code = "func a() {\n\treturn \"é\" // note\n}\n";
        let after = |new: &str| {
            let mut spans = highlight(Lang::Go, code);
            shift(&mut spans, code, new);
            assert!(spans.iter().all(|span| span.range.start < span.range.end), "{new:?}");
            assert!(spans.windows(2).all(|pair| pair[0].range.end <= pair[1].range.start), "{new:?}");
            spans.into_iter().map(|span| new[span.range].to_string()).collect::<Vec<_>>()
        };
        assert_eq!(after(code), ["func", "a", "return", "\"é\"", "// note"]);
        // Letters at the end of a word and inside of it look like the word.
        assert_eq!(after(&code.replace("note", "notes"))[4], "// notes");
        assert_eq!(after(&code.replace("return", "re!turn"))[2..], ["re!turn", "\"é\"", "// note"]);
        assert_eq!(after(&code.replace("return", "    return"))[2..], ["return", "\"é\"", "// note"]);
        assert_eq!(after(&code.replace("return", "yield"))[2..], ["yield", "\"é\"", "// note"]);
        // Two letters with the same first byte.
        assert_eq!(after(&code.replace("é", "è"))[3..], ["\"è\"", "// note"]);
        assert_eq!(after(&code.replace("return \"é\"", ""))[2..], ["// note"]);
        assert_eq!(after(&code.replace("\treturn \"é\"", "\tx"))[2..], ["// note"]);
        assert!(after("").is_empty());
        after("پ");
    }

    /// Every language with its colours and its outline.
    #[test]
    fn languages_are_coloured_and_outlined() {
        use Role::*;
        type Case = (Lang, &'static str, &'static [(&'static str, Role)], &'static [&'static str]);
        let cases: &[Case] = &[
            (
                Lang::Go,
                "package a\n\n// Note\nconst Max = 3\n\ntype Store struct{}\n\nfunc (s *Store) Get(id string) error {\n\tif id == \"\" {\n\t\treturn nil\n\t}\n\treturn open(id)\n}\n",
                &[
                    ("package", Keyword),
                    ("// Note", Comment),
                    ("return", Keyword),
                    ("nil", Keyword),
                    ("\"\"", String),
                    ("Get", Function),
                    ("open", Function),
                    ("string", Type),
                ],
                &["Max 3", "Store 5", "Get 7"],
            ),
            (
                Lang::TypeScript,
                "// Note\nexport interface User { id: string }\nexport const load = async (id: string) => fetch(`/u/${id}`)\nconst limit = 3\nclass Api {\n  get(): boolean { return true }\n}\n",
                &[
                    ("// Note", Comment),
                    ("export", Keyword),
                    ("User", Type),
                    ("fetch", Function),
                    ("/u/", String),
                    ("true", Keyword),
                    ("string", Type),
                ],
                &["User 1", "load 2", "limit 3", "Api 4", "get 5"],
            ),
            (
                Lang::Tsx,
                "function App() {\n  return <div className=\"x\">{t('hi')}</div>\n}\n",
                &[
                    ("function", Keyword),
                    ("App", Type),
                    ("\"x\"", String),
                    ("'hi'", String),
                    ("div", Keyword),
                ],
                &["App 0"],
            ),
            (
                Lang::JavaScript,
                "/* Note */\nfunction add(a) { return a + 'b' }\n",
                &[("/* Note */", Comment), ("function", Keyword), ("add", Function), ("'b'", String)],
                &["add 1"],
            ),
            (
                Lang::Rust,
                "// Note\nstruct Store;\nimpl Store {\n    fn get(&self) -> Option<u8> { todo(\"x\") }\n}\n",
                &[
                    ("// Note", Comment),
                    ("struct", Keyword),
                    ("Store", Type),
                    ("get", Function),
                    ("\"x\"", String),
                    ("u8", Type),
                ],
                &["Store 1", "get 3"],
            ),
            (
                Lang::Python,
                "# Note\nLIMIT = 3\nclass Store:\n    def get(self):\n        return open('x') or None\n",
                &[
                    ("# Note", Comment),
                    ("class", Keyword),
                    ("get", Function),
                    ("'x'", String),
                    ("None", Keyword),
                ],
                &["LIMIT 1", "Store 2", "get 3"],
            ),
            (
                Lang::Kotlin,
                "// Note\nclass Store(val id: String) {\n    fun get(): Int {\n        return open(\"x\") ?: null\n    }\n}\n",
                &[
                    ("// Note", Comment),
                    ("class", Keyword),
                    ("Store", Type),
                    ("String", Type),
                    ("get", Function),
                    ("open", Function),
                    ("\"x\"", String),
                    ("return", Keyword),
                    ("null", Keyword),
                ],
                &["Store 1", "get 2"],
            ),
            (
                Lang::Sql,
                "-- Note\nCREATE TABLE users (id INT);\nSELECT 'x' FROM users;\n",
                &[("-- Note", Comment), ("CREATE", Keyword), ("SELECT", Keyword), ("'x'", String)],
                &["users 1"],
            ),
            (
                Lang::Proto,
                "// Note\nsyntax = \"proto3\";\nmessage User { string id = 1; }\nservice Users { rpc Get (User) returns (User); }\n",
                &[("// Note", Comment), ("\"proto3\"", String), ("message", Keyword), ("string", Type)],
                &["User 2", "Users 3", "Get 3"],
            ),
            (
                Lang::Hcl,
                "# Note\nresource \"aws_vpc\" \"main\" {\n  cidr = join(\"/\", [var.ip, true])\n}\n",
                &[
                    ("# Note", Comment),
                    ("resource", Keyword),
                    ("\"aws_vpc\"", String),
                    ("join", Function),
                    ("true", Keyword),
                ],
                &["resource \"aws_vpc\" \"main\" 1"],
            ),
            (
                Lang::Bash,
                "# Note\nstart() {\n  if true; then echo \"x\"; fi\n}\n",
                &[("# Note", Comment), ("start", Function), ("if", Keyword), ("\"x\"", String)],
                &["start 1"],
            ),
            (
                Lang::Css,
                "/* Note */\n.card { color: red; content: \"x\"; }\n",
                &[("/* Note */", Comment), ("\"x\"", String), ("color", Function)],
                &[".card 1"],
            ),
            (
                Lang::Markdown,
                "# Title\n\nText with `code`.\n\n```go\nfunc main() {}\n```\n\n## Next\n",
                &[("Title", Keyword), ("code", String), ("func", Keyword)],
                &["Title 0", "Next 8"],
            ),
            (
                Lang::Json,
                "{\"a\": \"b\", \"c\": null}\n",
                &[("\"a\"", Function), ("\"b\"", String), ("null", Keyword)],
                &[],
            ),
            (
                Lang::Yaml,
                "# Note\nname: \"x\"\non: true\n",
                &[("# Note", Comment), ("name", Function), ("\"x\"", String), ("true", Keyword)],
                &[],
            ),
            (
                Lang::Toml,
                "# Note\n[a]\nname = \"x\"\n",
                &[("# Note", Comment), ("name", Function), ("\"x\"", String)],
                &[],
            ),
            (
                Lang::Html,
                "<!-- Note -->\n<a href=\"x\">y</a>\n",
                &[("<!-- Note -->", Comment), ("a", Keyword), ("x", String)],
                &[],
            ),
        ];
        let mut problems = Vec::new();
        for (lang, text, roles, outline) in cases {
            for (word, wanted) in *roles {
                // Skip the letters inside "Note" and tags that come first.
                let found = role(*lang, text, word).or_else(|| {
                    let at = text.rfind(word).unwrap();
                    (highlight(*lang, text).into_iter()).find(|s| s.range.contains(&at)).map(|s| s.role)
                });
                if found != Some(*wanted) {
                    problems.push(format!("{lang:?} {word}: {found:?}, wanted {wanted:?}"));
                }
            }
            let found: Vec<_> =
                symbols(*lang, text).iter().map(|s| format!("{} {}", s.name, s.line)).collect();
            if found != *outline {
                problems.push(format!("{lang:?} outline: {found:?}"));
            }
        }
        assert!(problems.is_empty(), "\n{}", problems.join("\n"));
    }

    #[test]
    fn files_are_recognised_by_name() {
        assert_eq!(Lang::of("src/a.go"), Some(Lang::Go));
        assert_eq!(Lang::of("web/App.TSX"), Some(Lang::Tsx));
        assert_eq!(Lang::of("a.mts"), Some(Lang::TypeScript));
        assert_eq!(Lang::of("deploy/main.tf"), Some(Lang::Hcl));
        assert_eq!(Lang::of(".zshrc"), Some(Lang::Bash));
        assert_eq!(Lang::of("LICENSE"), None);
        assert_eq!(Lang::of("archive.go.zip"), None);
    }

    #[test]
    fn broken_code_still_gets_colours() {
        assert_eq!(role(Lang::Go, "func (((\nreturn \"x\"\n}}}", "\"x\""), Some(Role::String));
    }

    #[test]
    fn sql_in_markdown_is_coloured() {
        let sql = "-- سلام\nSELECT count(*) FROM users\nWHERE note = 'a\nb';\n";
        let words = |lang, text: &str| -> Vec<(String, Role)> {
            let spans = highlight(lang, text);
            assert!(spans.windows(2).all(|pair| pair[0].range.end <= pair[1].range.start), "{text:?}");
            spans.into_iter().map(|span| (text[span.range].to_string(), span.role)).collect()
        };
        let alone = words(Lang::Sql, sql);
        assert!(alone.contains(&("SELECT".into(), Role::Keyword)));

        let text =
            format!("# Title\n\n```sql\n{sql}```\n\nText with `code`.\n\n```SQL\n{sql}```\n\n## Next\n");
        let found = words(Lang::Markdown, &text);
        let count = alone.len();
        let first = found.windows(count).position(|part| part == alone).expect("the first block");
        let last = found.windows(count).rposition(|part| part == alone).expect("the second block");
        assert!(first + count < last, "{found:?}");
        assert!(found[..first].iter().any(|(word, _)| word.contains("Title")), "{found:?}");
        assert!(found[first + count..last].iter().any(|(word, _)| word.contains("code")), "{found:?}");
        assert!(found[last + count..].iter().any(|(word, _)| word.contains("Next")), "{found:?}");

        // The marks of a quote are not a part of the text that goes over two lines.
        let quote =
            format!("```sql\n{sql}```\n").lines().map(|line| format!("> {line}\n")).collect::<String>();
        let found = words(Lang::Markdown, &quote);
        for part in [("SELECT", Role::Keyword), ("'a\n", Role::String), ("b'", Role::String)] {
            assert!(found.contains(&(part.0.to_string(), part.1)), "{part:?} is missing in {found:?}");
        }

        // A block without a language, or in another one, is not SQL.
        assert!(words(Lang::Markdown, "```\nSELECT 1\n```\n").iter().all(|(word, _)| word != "SELECT"));
    }

    #[test]
    fn spans_are_in_order_and_cut_at_letters() {
        let text = "// سلام\nfunc a() { b(\"é\\n\") }\n";
        let spans = highlight(Lang::Go, text);
        assert!(spans.windows(2).all(|pair| pair[0].range.end <= pair[1].range.start));
        assert!(spans.iter().all(|span| text.get(span.range.clone()).is_some()));
        assert!(!spans.is_empty());
    }
}
