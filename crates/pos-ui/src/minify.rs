//! Serve-time size reduction of CSS and JavaScript (BUILD_SPEC 13.4 budgets; 9.2 and 9.7 allow
//! no preprocessor and no bundler). The embedded sources keep their comments and layout;
//! [`crate::assets::serve`] sends the reduced bytes, so every crate that serves through pos-ui
//! gets the same treatment.
//!
//! Both reducers are conservative. When the input has a construct they do not handle, they
//! return `None` and the original bytes are served unchanged:
//! - [`css`]: an unterminated string or comment, a newline inside a string, or a comment glued
//!   between two word characters (removing it would merge two tokens);
//! - [`js`]: a line with an odd number of backticks (a template literal spanning lines), a line
//!   ending in a backslash (a string continuation), or an unterminated block comment.

/// Minified CSS: comments removed, runs of whitespace collapsed to one space, no space next to
/// `{` `}` `;` `,` or after `:`, and no `;` right before `}`. Strings, unquoted `url(...)`
/// values and escapes are copied verbatim, and a space before `:` is kept (a descendant
/// combinator in a selector such as `.a :focus`).
pub fn css(src: &str) -> Option<String> {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut space = false;
    let mut last_escaped = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let end = i + 2 + src.get(i + 2..)?.find("*/")? + 2;
            let glued = !space
                && out.as_bytes().last().is_some_and(|c| is_word(*c))
                && bytes.get(end).is_some_and(|c| is_word(*c));
            if glued {
                return None;
            }
            i = end;
            continue;
        }
        if b.is_ascii_whitespace() {
            space = true;
            i += 1;
            continue;
        }
        flush_space(&mut out, &mut space, b, last_escaped);
        last_escaped = false;
        match b {
            b'"' | b'\'' => {
                let start = i;
                i += 1;
                loop {
                    let c = *bytes.get(i)?;
                    match c {
                        b'\\' => i += 2,
                        b'\n' => return None,
                        _ => {
                            i += 1;
                            if c == b {
                                break;
                            }
                        }
                    }
                }
                out.push_str(src.get(start..i)?);
            }
            b'\\' => {
                let ch = src.get(i + 1..)?.chars().next()?;
                out.push('\\');
                out.push(ch);
                i += 1 + ch.len_utf8();
                last_escaped = true;
            }
            b'(' if is_unquoted_url_start(&out, bytes, i) => {
                // url( followed by an unquoted value: copy it verbatim up to the closing paren.
                let close = i + src.get(i..)?.find(')')?;
                out.push_str(src.get(i..=close)?);
                i = close + 1;
            }
            _ => {
                if b == b'}' && out.ends_with(';') {
                    out.pop();
                }
                let ch = src.get(i..)?.chars().next()?;
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    Some(out)
}

/// `true` when `(` at `i` opens an unquoted `url(` value (the `url` was just emitted).
fn is_unquoted_url_start(out: &str, bytes: &[u8], i: usize) -> bool {
    let emitted = out.as_bytes();
    let named_url = emitted.len() >= 3 && emitted[emitted.len() - 3..].eq_ignore_ascii_case(b"url");
    named_url
        && bytes
            .get(i + 1..)
            .and_then(|rest| rest.iter().find(|c| !c.is_ascii_whitespace()))
            .is_some_and(|c| *c != b'"' && *c != b'\'')
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'%' | b')' | b']')
}

/// Writes the pending single space unless it touches punctuation that makes it insignificant.
fn flush_space(out: &mut String, space: &mut bool, next: u8, last_escaped: bool) {
    if !std::mem::take(space) {
        return;
    }
    let drop_after = !last_escaped
        && out
            .as_bytes()
            .last()
            .is_none_or(|c| matches!(c, b'{' | b'}' | b';' | b',' | b':'));
    if !drop_after && !matches!(next, b'{' | b'}' | b';' | b',') {
        out.push(' ');
    }
}

/// JavaScript without whole-line comments, indentation, trailing whitespace and blank lines.
/// Code is never rewritten: a comment that follows code on the same line stays, every kept line
/// keeps its own newline (automatic semicolon insertion sees the same line breaks), and regular
/// expressions are untouched.
pub fn js(src: &str) -> Option<String> {
    for line in src.lines() {
        if odd_backticks(line) || line.trim_end().ends_with('\\') {
            return None;
        }
    }
    let mut out = String::with_capacity(src.len());
    let mut in_block = false;
    for line in src.lines() {
        let mut rest = line.trim();
        if in_block {
            match rest.find("*/") {
                Some(end) => {
                    rest = rest[end + 2..].trim_start();
                    in_block = false;
                }
                None => continue,
            }
        }
        loop {
            if rest.starts_with("//") {
                rest = "";
            } else if let Some(body) = rest.strip_prefix("/*") {
                match body.find("*/") {
                    Some(end) => {
                        rest = body[end + 2..].trim_start();
                        continue;
                    }
                    None => {
                        in_block = true;
                        rest = "";
                    }
                }
            }
            break;
        }
        if !rest.is_empty() {
            out.push_str(rest);
            out.push('\n');
        }
    }
    (!in_block).then_some(out)
}

/// Counts backticks that are not escaped with a backslash.
fn odd_backticks(line: &str) -> bool {
    let mut count = 0_u32;
    let mut escaped = false;
    for c in line.chars() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '`' {
            count += 1;
        }
    }
    count % 2 == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_keeps_meaningful_spaces_and_strings() {
        let src = r#"/* header */
.a :focus-visible,
.b > .c {
  grid-template-areas: "body media" "foot foot";
  width: calc(100% - 2 * var(--x));
  font: 400 1rem/1.5 "DM Sans", system-ui;
  content: "a  ;  b";
  transition: transform var(--t) var(--e), opacity 1s;
  color: red !important;
}
@media (min-width: 640px) and (max-width: 1023px) {
  .d { display: none; }
}
"#;
        let out = css(src).unwrap();
        assert_eq!(
            out,
            r#".a :focus-visible,.b > .c{grid-template-areas:"body media" "foot foot";width:calc(100% - 2 * var(--x));font:400 1rem/1.5 "DM Sans",system-ui;content:"a  ;  b";transition:transform var(--t) var(--e),opacity 1s;color:red !important}@media (min-width:640px) and (max-width:1023px){.d{display:none}}"#
        );
        assert_eq!(css(&out).unwrap(), out, "idempotent");
    }

    #[test]
    fn css_refuses_what_it_cannot_reduce_safely() {
        assert!(css("a { content: \"x }").is_none(), "unterminated string");
        assert!(
            css("a { color: red } /* open").is_none(),
            "unterminated comment"
        );
        assert!(
            css("a/**/b { }").is_none(),
            "comment glued between two words"
        );
        assert!(
            css("a { content: \"x\ny\" }").is_none(),
            "newline in a string"
        );
        assert_eq!(
            css(".x { background: url(../img/a b.png) }").unwrap(),
            ".x{background:url(../img/a b.png)}",
            "unquoted url() copied verbatim"
        );
        assert_eq!(
            css(r".sm\: b { x: y }").unwrap(),
            r".sm\: b{x:y}",
            "an escaped colon keeps the descendant space"
        );
    }

    #[test]
    fn js_strips_whole_line_comments_and_indentation_only() {
        let src = "// header\n/**\n * doc\n */\nexport function f(a) {\n  // inside\n  const re = /\\/\\*x/; // trailing stays\n  /* one */ return a; /* two */\n}\n\n";
        let out = js(src).unwrap();
        assert_eq!(
            out,
            "export function f(a) {\nconst re = /\\/\\*x/; // trailing stays\nreturn a; /* two */\n}\n"
        );
        assert_eq!(js(&out).unwrap(), out, "idempotent");
    }

    #[test]
    fn js_refuses_multiline_templates_continuations_and_open_comments() {
        assert!(js("const t = `a\nb`;\n").is_none());
        assert!(js("const s = \"a\\\nb\";\n").is_none());
        assert!(js("/* open\nconst a = 1;\n").is_none());
        assert_eq!(
            js("const t = `a ${`b`} c`;\n").unwrap(),
            "const t = `a ${`b`} c`;\n",
            "single-line templates are fine"
        );
        assert_eq!(js("const s = \"\\`\";\n").unwrap(), "const s = \"\\`\";\n");
    }
}
