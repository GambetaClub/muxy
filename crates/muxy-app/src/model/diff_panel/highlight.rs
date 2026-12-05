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
}

pub(crate) type Spans = Vec<(Range<usize>, Role)>;

const ROLES: [(Role, &str); 8] = [
    (Role::Comment, "comment, punctuation.definition.comment"),
    (Role::String, "string, constant.other.symbol, markup.raw"),
    (
        Role::Constant,
        "constant.numeric, constant.language, constant.character, constant.other, variable.other.constant, markup.heading",
    ),
    (
        Role::Keyword,
        "keyword, storage, variable.language, support.type.property-name.json, markup.bold",
    ),
    (
        Role::Function,
        "entity.name.function, support.function, meta.function-call variable.function, variable.function, markup.underline.link",
    ),
    (
        Role::Type,
        "entity.name.type, entity.name.class, entity.name.struct, entity.name.enum, entity.name.trait, support.type, support.class, storage.type.primitive, entity.name.namespace",
    ),
    (Role::Tag, "entity.name.tag, meta.tag, markup.list"),
    (
        Role::Attribute,
        "entity.other.attribute-name, support.type.property-name, meta.attribute",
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
    }
    Some(spans)
}
