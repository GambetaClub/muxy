use std::ops::Range;
use std::str::FromStr;
use std::sync::OnceLock;
use syntect::highlighting::{
    Color, HighlightState, Highlighter, RangedHighlightIterator, ScopeSelectors, StyleModifier,
    Theme, ThemeItem,
};
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Role {
    Comment = 1,
    String,
    Constant,
    Keyword,
    Function,
    Type,
    Tag,
    Attribute,
    Variable,
    Plain,
    Markup,
}

pub(crate) type Spans = Vec<(Range<usize>, Role)>;

const ROLES: [(Role, &str); 11] = [
    (Role::Comment, "comment, punctuation.definition.comment"),
    (
        Role::String,
        "string, constant.other.symbol, markup.raw, punctuation.definition.string",
    ),
    (
        Role::Constant,
        "constant.numeric, constant.language, constant.character, constant.other, variable.other.constant, markup.heading",
    ),
    (
        Role::Keyword,
        "keyword, storage, variable.language, support.type.property-name.json",
    ),
    (
        Role::Function,
        "entity.name.function, support.function, meta.function-call variable.function, variable.function, markup.underline.link",
    ),
    (
        Role::Type,
        "entity.name.type, entity.name.class, entity.name.struct, entity.name.enum, entity.name.trait, support.type, support.class, storage.type.primitive, storage.type.numeric, storage.type.rust, entity.name.namespace",
    ),
    (Role::Tag, "entity.name.tag, meta.tag"),
    (
        Role::Attribute,
        "entity.other.attribute-name, support.type.property-name, meta.attribute",
    ),
    (
        Role::Variable,
        "variable.parameter, variable.other.member, variable.other.readwrite, variable.other.object, variable.other.property, meta.function.parameters variable",
    ),
    (
        Role::Plain,
        "keyword.operator, punctuation.separator, punctuation.terminator, punctuation.accessor, punctuation.section, meta.brace",
    ),
    (
        Role::Markup,
        "markup.list punctuation.definition.list, punctuation.definition.list_item, punctuation.definition.list.begin, markup.bold, markup.italic, punctuation.definition.bold, punctuation.definition.italic",
    ),
];

struct Grammar {
    syntaxes: SyntaxSet,
    theme: Theme,
}

fn grammar() -> &'static Grammar {
    static GRAMMAR: OnceLock<Grammar> = OnceLock::new();
    GRAMMAR.get_or_init(|| Grammar {
        syntaxes: two_face::syntax::extra_newlines(),
        theme: Theme {
            scopes: ROLES
                .iter()
                .filter_map(|(role, selector)| {
                    Some(ThemeItem {
                        scope: ScopeSelectors::from_str(selector).ok()?,
                        style: StyleModifier {
                            foreground: Some(Color {
                                r: *role as u8,
                                g: 0,
                                b: 0,
                                a: 255,
                            }),
                            ..StyleModifier::default()
                        },
                    })
                })
                .collect(),
            ..Theme::default()
        },
    })
}

fn syntax<'a>(
    syntaxes: &'a SyntaxSet,
    path: &str,
    first_line: &str,
) -> Option<&'a SyntaxReference> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let extension = match name
        .rsplit_once('.')
        .map_or(name, |(_, extension)| extension)
    {
        "jsx" | "mjs" | "cjs" => "js",
        "mts" | "cts" => "ts",
        extension => extension,
    };
    syntaxes
        .find_syntax_by_extension(name)
        .or_else(|| syntaxes.find_syntax_by_extension(extension))
        .or_else(|| syntaxes.find_syntax_by_first_line(first_line))
}

pub(crate) fn highlight(path: &str, lines: &[String]) -> Option<Vec<Spans>> {
    let grammar = grammar();
    let syntax = syntax(
        &grammar.syntaxes,
        path,
        lines.first().map_or("", String::as_str),
    )?;
    let highlighter = Highlighter::new(&grammar.theme);
    let mut parser = ParseState::new(syntax);
    let mut state = HighlightState::new(&highlighter, ScopeStack::new());
    let mut line = String::new();
    let rust = syntax.name == "Rust";
    let mut spans = Vec::with_capacity(lines.len());
    for text in lines {
        line.clear();
        line.push_str(text);
        line.push('\n');
        let Ok(operations) = parser.parse_line(&line, &grammar.syntaxes) else {
            spans.push(Vec::new());
            continue;
        };
        spans.push(
            RangedHighlightIterator::new(&mut state, &operations, &line, &highlighter)
                .filter_map(|(style, _, range)| {
                    let role = ROLES
                        .get(usize::from(style.foreground.r).checked_sub(1)?)?
                        .0;
                    let end = range.end.min(text.len());
                    (range.start < end).then_some((range.start..end, role))
                })
                .collect(),
        );
        if rust && let Some(line) = spans.last_mut() {
            type_names(text, line);
        }
    }
    Some(spans)
}

fn type_names(text: &str, spans: &mut Spans) {
    static TYPE: OnceLock<Option<regex::Regex>> = OnceLock::new();
    let Some(pattern) =
        TYPE.get_or_init(|| regex::Regex::new(r"\b[A-Z][A-Za-z0-9]*[a-z][A-Za-z0-9]*\b").ok())
    else {
        return;
    };
    for found in pattern.find_iter(text) {
        let range = found.range();
        if !spans
            .iter()
            .any(|(span, _)| span.start < range.end && range.start < span.end)
        {
            spans.push((range, Role::Type));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn role(path: &str, text: &str, token: &str) -> Option<Role> {
        let lines: Vec<String> = text.lines().map(str::to_owned).collect();
        let spans = highlight(path, &lines).expect("grammar");
        let (line, column) = lines
            .iter()
            .enumerate()
            .find_map(|(index, line)| line.find(token).map(|column| (index, column)))
            .expect("token");
        spans[line]
            .iter()
            .find(|(range, _)| range.contains(&column))
            .map(|(_, role)| *role)
    }

    #[test]
    fn types_operators_parameters_and_markup_get_their_own_roles() {
        let rust = "fn add(count: u32) -> u32 {\n    count += 1;\n}\n";
        let markdown = "# Title\n\nSome **bold** text.\n\n- one\n";
        for (path, text, token, expected) in [
            ("a.rs", rust, "u32", Some(Role::Type)),
            (
                "a.rs",
                "struct A {\n    name: String,\n}\n",
                "String",
                Some(Role::Type),
            ),
            ("a.rs", rust, "+=", Some(Role::Plain)),
            ("a.rs", rust, "fn", Some(Role::Keyword)),
            ("a.md", markdown, "**", Some(Role::Markup)),
            ("a.md", markdown, "- ", Some(Role::Markup)),
        ] {
            assert_eq!(role(path, text, token), expected, "{token} in {path}");
        }
    }
}
