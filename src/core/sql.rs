//! Colours SQL and lists what it creates. A grammar for all its dialects would be
//! 13 MB, more than a third of the app, and these few rules cover what is read.

use std::sync::LazyLock;

use regex::Regex;

use super::syntax::{Role, Span, Symbol, SymbolKind};

const KEYWORDS: &str = " ADD AFTER ALL ALTER ANALYZE AND ANY AS ASC AUTO_INCREMENT BEFORE BEGIN BETWEEN BY \
    CALL CASCADE CASE CHECK COLLATE COLUMN COMMENT COMMIT CONCURRENTLY CONFLICT CONSTRAINT CREATE CROSS \
    CURRENT_DATE CURRENT_TIMESTAMP DATABASE DECLARE DEFAULT DEFERRABLE DELETE DESC DISTINCT DO DROP EACH ELSE \
    ELSIF END ENGINE EXCEPT EXCLUDE EXECUTE EXISTS EXPLAIN EXTENSION FALSE FETCH FILTER FIRST FOR FOREIGN FROM \
    FULL FUNCTION GENERATED GRANT GROUP HAVING IDENTITY IF ILIKE IMMUTABLE IN INDEX INNER INSERT INTERSECT INTO \
    IS JOIN KEY LANGUAGE LAST LATERAL LEFT LIKE LIMIT LOCK LOOP MATERIALIZED MERGE NATURAL NEW NO NOT NOTHING \
    NULL NULLS OF OFFSET OLD ON ONLY OR ORDER OUTER OVER OWNER PARTITION PRIMARY PROCEDURE RAISE RECURSIVE \
    REFERENCES RENAME REPLACE RESTRICT RETURN RETURNING RETURNS REVOKE RIGHT ROLLBACK ROW ROWS SAVEPOINT SCHEMA \
    SELECT SEQUENCE SET SHOW STABLE STORED TABLE TEMP TEMPORARY THEN TO TRANSACTION TRIGGER TRUE TRUNCATE TYPE \
    UNION UNIQUE UNLOGGED UPDATE USING VACUUM VALUES VIEW VOLATILE WHEN WHERE WINDOW WITH ";

const TYPES: &str = " BIGINT BIGSERIAL BINARY BIT BLOB BOOL BOOLEAN BYTEA CHAR CHARACTER CLOB DATE DATETIME \
    DECIMAL DOUBLE ENUM FLOAT INET INT INTEGER INTERVAL JSON JSONB MEDIUMINT NUMERIC NVARCHAR PRECISION REAL \
    SERIAL SMALLINT SMALLSERIAL TEXT TIME TIMESTAMP TIMESTAMPTZ TINYINT TSVECTOR UNSIGNED UUID VARBINARY VARCHAR \
    VARYING XML ";

/// The name after one of these is a table or a type.
const NAMES: &str = " FROM INTO JOIN REFERENCES TABLE TYPE UPDATE VIEW ";

pub fn highlight(text: &str) -> Vec<Span> {
    static PARTS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?s)(?<comment>--[^\n]*|/\*.*?(?:\*/|\z))|(?<string>'(?:[^']|'')*'?)|"[^"]*"?|`[^`]*`?|(?<word>[\pL_][\w$]*)(?<call>\()?"#,
        )
        .expect("the parts of SQL")
    });
    let mut spans = Vec::new();
    let mut before = String::new();
    for part in PARTS.captures_iter(text) {
        let mut add = |found: regex::Match, role| spans.push(Span { range: found.range(), role });
        if let Some(comment) = part.name("comment") {
            add(comment, Role::Comment);
        } else if let Some(string) = part.name("string") {
            add(string, Role::String);
        } else if let Some(word) = part.name("word") {
            let upper = format!(" {} ", word.as_str().to_uppercase());
            if KEYWORDS.contains(&upper) {
                add(word, Role::Keyword);
            } else if TYPES.contains(&upper) || (!before.is_empty() && NAMES.contains(&before)) {
                add(word, Role::Type);
            } else if part.name("call").is_some() {
                add(word, Role::Function);
            }
            before = upper;
        }
    }
    spans
}

pub fn symbols(text: &str) -> Vec<Symbol> {
    static CREATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?im)^[ \t]*create\s+(?:\w+\s+){0,3}?(table|view|type|function|procedure|trigger|index)\s+(?:concurrently\s+)?(?:if\s+not\s+exists\s+)?([\w.$"`]+)"#,
        )
        .expect("what SQL creates")
    });
    let (mut line, mut counted) = (0, 0);
    let mut symbol = |found: regex::Captures| {
        let (kind, name) = (found.get(1)?, found.get(2)?);
        line += text[counted..name.start()].matches('\n').count();
        counted = name.start();
        let kind = match kind.as_str().to_lowercase().as_str() {
            "table" | "view" | "type" => SymbolKind::Type,
            "function" | "procedure" => SymbolKind::Function,
            _ => SymbolKind::Value,
        };
        Some(Symbol { name: name.as_str().replace(['"', '`'], ""), kind, line })
    };
    CREATE.captures_iter(text).filter_map(&mut symbol).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "-- Users don't pay\n\
        create table if not exists public.users (\n  id uuid primary key,\n  \"select\" text default 'it''s; --'\n);\n\
        CREATE UNIQUE INDEX CONCURRENTLY users_name ON users (name);\n\
        /* create table no (\n */\n\
        create or replace function touch() returns trigger as $$ begin return new; end $$;\n\
        select count(*) from users where note = 'open";

    #[test]
    fn sql_is_coloured() {
        let spans = highlight(TEXT);
        let words: Vec<_> = spans.iter().map(|span| (&TEXT[span.range.clone()], span.role)).collect();
        for wanted in [
            ("-- Users don't pay", Role::Comment),
            ("create", Role::Keyword),
            ("uuid", Role::Type),
            ("'it''s; --'", Role::String),
            ("/* create table no (\n */", Role::Comment),
            ("return", Role::Keyword),
            ("count", Role::Function),
            ("users", Role::Type),
            ("'open", Role::String),
        ] {
            assert!(words.contains(&wanted), "{wanted:?} is missing in {words:?}");
        }
        assert!(!words.iter().any(|(word, _)| word.contains("\"select\"") || *word == "note"));
        assert!(spans.windows(2).all(|pair| pair[0].range.end <= pair[1].range.start));
    }

    #[test]
    fn sql_is_outlined() {
        let found: Vec<_> = symbols(TEXT).into_iter().map(|it| (it.name, it.kind, it.line)).collect();
        let wanted = [
            ("public.users".to_string(), SymbolKind::Type, 1),
            ("users_name".to_string(), SymbolKind::Value, 5),
            ("touch".to_string(), SymbolKind::Function, 8),
        ];
        assert_eq!(found, wanted);
    }
}
