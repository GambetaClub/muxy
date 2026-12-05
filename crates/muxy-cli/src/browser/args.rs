use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::time::Duration;

use muxy_app_core::browser::automation::{self, DEFAULT_WAIT};
use serde_json::{Map, Value};

const SCREENSHOT_TIME: Duration = Duration::from_secs(20);

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Invocation {
    pub(crate) verb: &'static str,
    pub(crate) args: Map<String, Value>,
    pub(crate) output: Output,
    pub(crate) extra_time: Duration,
    pub(crate) out: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Output {
    Json,
    Page,
    Screenshot,
}

impl Invocation {
    fn new(verb: &'static str) -> Self {
        Self {
            verb,
            args: Map::new(),
            output: Output::Json,
            extra_time: Duration::ZERO,
            out: None,
        }
    }
    fn arg(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.args.insert(key.to_owned(), value.into());
        self
    }
    fn optional(self, key: &str, value: Option<impl Into<Value>>) -> Self {
        match value {
            Some(value) => self.arg(key, value),
            None => self,
        }
    }
    fn output(self, output: Output) -> Self {
        Self { output, ..self }
    }
    fn waiting(self, default: Duration) -> Self {
        Self {
            extra_time: automation::timeout(&self.args, default),
            ..self
        }
    }
}

fn verb(action: &str) -> Option<&'static str> {
    Some(match action {
        "read" => "browser.read",
        "eval" => "browser.eval",
        "click" => "browser.click",
        "type" => "browser.type",
        "fill" => "browser.fill",
        "press" => "browser.press",
        "select" => "browser.select",
        "hover" => "browser.hover",
        "scroll-into-view" => "browser.scrollIntoView",
        "check" | "uncheck" => "browser.setChecked",
        "is" => "browser.is",
        "wait" => "browser.wait",
        "wait-for" => "browser.waitFor",
        "get-text" => "browser.getText",
        "get-html" => "browser.getHTML",
        "get-value" => "browser.getValue",
        "get-attribute" => "browser.getAttribute",
        "get-count" => "browser.getCount",
        "find" => "browser.find",
        "snapshot" => "browser.snapshot",
        "screenshot" => "browser.screenshot",
        "storage get" => "browser.storage.get",
        "storage set" => "browser.storage.set",
        "storage clear" => "browser.storage.clear",
        _ => return None,
    })
}

#[allow(clippy::too_many_lines)]
pub(crate) fn invocation(words: &[&str]) -> io::Result<Invocation> {
    let (action, rest) = match words {
        [group @ "storage", action, rest @ ..] => (format!("{group} {action}"), rest),
        [action, rest @ ..] => ((*action).to_owned(), rest),
        [] => return Err(unknown()),
    };
    let request = Invocation::new(verb(&action).ok_or_else(unknown)?);
    let usage = |shape: &str| format!("{action} {shape}");
    let simple = |shape: &str, count| Given::parse(rest, usage(shape), count, &[], &[]);
    Ok(match action.as_str() {
        "read" => {
            let given = Given::parse(rest, usage("<tab-id> [--json]"), 1..=1, &[], &["--json"])?;
            request
                .arg("tabId", given.word(0))
                .output(if given.flag("--json") {
                    Output::Json
                } else {
                    Output::Page
                })
        }
        "screenshot" => {
            let given = Given::parse(rest, usage("<tab-id> [--out FILE]"), 1..=1, &["--out"], &[])?;
            Invocation {
                extra_time: SCREENSHOT_TIME,
                out: given
                    .value("--out")
                    .map(|file| std::path::absolute(Path::new(file)))
                    .transpose()?,
                ..request
                    .arg("tabId", given.word(0))
                    .output(Output::Screenshot)
            }
        }
        "eval" => {
            let given = simple("<tab-id> <javascript>", 2..=2)?;
            request
                .arg("tabId", given.word(0))
                .arg("script", given.word(1))
        }
        "click" | "hover" | "scroll-into-view" | "get-text" | "get-value" | "get-count" => {
            let given = simple("<tab-id> <selector>", 2..=2)?;
            request
                .arg("tabId", given.word(0))
                .arg("selector", given.word(1))
        }
        "check" | "uncheck" => {
            let given = simple("<tab-id> <selector>", 2..=2)?;
            request
                .arg("tabId", given.word(0))
                .arg("selector", given.word(1))
                .arg("checked", action == "check")
        }
        "fill" => {
            let given = simple("<tab-id> <selector> <text>", 3..=3)?;
            request
                .arg("tabId", given.word(0))
                .arg("selector", given.word(1))
                .arg("text", given.word(2))
        }
        "type" => {
            let given = Given::parse(
                rest,
                usage("<tab-id> <selector> <text> [--submit]"),
                3..=3,
                &[],
                &["--submit"],
            )?;
            request
                .arg("tabId", given.word(0))
                .arg("selector", given.word(1))
                .arg("text", given.word(2))
                .arg("submit", given.flag("--submit"))
        }
        "press" => {
            let given = simple("<tab-id> <key> [selector]", 2..=3)?;
            request
                .arg("tabId", given.word(0))
                .arg("key", given.word(1))
                .optional("selector", given.optional(2))
        }
        "select" => {
            let given = simple("<tab-id> <selector> <value>", 3..=3)?;
            request
                .arg("tabId", given.word(0))
                .arg("selector", given.word(1))
                .arg("value", given.word(2))
        }
        "is" => {
            let given = simple(
                "<tab-id> visible|hidden|enabled|disabled|checked <selector>",
                3..=3,
            )?;
            request
                .arg("tabId", given.word(0))
                .arg(
                    "property",
                    given.choice(1, &["visible", "hidden", "enabled", "disabled", "checked"])?,
                )
                .arg("selector", given.word(2))
        }
        "get-attribute" => {
            let given = simple("<tab-id> <selector> <attribute>", 3..=3)?;
            request
                .arg("tabId", given.word(0))
                .arg("selector", given.word(1))
                .arg("attribute", given.word(2))
        }
        "get-html" | "snapshot" => {
            let given = simple("<tab-id> [selector]", 1..=2)?;
            request
                .arg("tabId", given.word(0))
                .optional("selector", given.optional(1))
        }
        "find" => {
            let given = simple("<tab-id> role|text|label|placeholder|testid <value>", 3..=3)?;
            request
                .arg("tabId", given.word(0))
                .arg(
                    "kind",
                    given.choice(1, &["role", "text", "label", "placeholder", "testid"])?,
                )
                .arg("value", given.word(2))
        }
        "wait" => {
            let given = Given::parse(
                rest,
                usage(WAIT),
                1..=1,
                &[
                    "--selector",
                    "--text",
                    "--url-contains",
                    "--function",
                    "--timeout-ms",
                ],
                &[],
            )?;
            request
                .arg("tabId", given.word(0))
                .optional("selector", given.value("--selector"))
                .optional("text", given.value("--text"))
                .optional("urlContains", given.value("--url-contains"))
                .optional("function", given.value("--function"))
                .optional(
                    "timeoutMs",
                    number(given.value("--timeout-ms"), "--timeout-ms")?,
                )
                .waiting(DEFAULT_WAIT)
        }
        "wait-for" => {
            let given = simple("<tab-id> <selector> [ms]", 2..=3)?;
            request
                .arg("tabId", given.word(0))
                .arg("selector", given.word(1))
                .optional("timeoutMs", number(given.optional(2), "ms")?)
                .waiting(DEFAULT_WAIT)
        }
        "storage get" => {
            let given = simple("<tab-id> <key> [local|session]", 2..=3)?;
            request
                .arg("tabId", given.word(0))
                .arg("key", given.word(1))
                .arg("kind", given.storage(2)?)
        }
        "storage set" => {
            let given = simple("<tab-id> <key> <value> [local|session]", 3..=4)?;
            request
                .arg("tabId", given.word(0))
                .arg("key", given.word(1))
                .arg("value", given.word(2))
                .arg("kind", given.storage(3)?)
        }
        "storage clear" => {
            let given = simple("<tab-id> [local|session]", 1..=2)?;
            request
                .arg("tabId", given.word(0))
                .arg("kind", given.storage(1)?)
        }
        _ => return Err(unknown()),
    })
}

const WAIT: &str = "<tab-id> [--selector SELECTOR] [--text TEXT] [--url-contains TEXT] \
                    [--function JAVASCRIPT] [--timeout-ms N]";

#[derive(Debug)]
struct Given<'a> {
    usage: String,
    words: Vec<&'a str>,
    values: BTreeMap<&'static str, &'a str>,
    flags: BTreeSet<&'static str>,
}

impl<'a> Given<'a> {
    fn parse(
        rest: &[&'a str],
        usage: String,
        count: RangeInclusive<usize>,
        values: &[&'static str],
        flags: &[&'static str],
    ) -> io::Result<Self> {
        let mut given = Self {
            usage,
            words: Vec::new(),
            values: BTreeMap::new(),
            flags: BTreeSet::new(),
        };
        let mut rest = rest.iter().copied();
        while let Some(word) = rest.next() {
            if word == "--" {
                given.words.extend(rest);
                break;
            }
            if let Some(option) = values.iter().copied().find(|option| *option == word) {
                let value = rest
                    .next()
                    .ok_or_else(|| invalid(&format!("missing value for {option}")))?;
                if given.values.insert(option, value).is_some() {
                    return Err(invalid(&format!("duplicate option {option}")));
                }
            } else if let Some(flag) = flags.iter().copied().find(|flag| *flag == word) {
                if !given.flags.insert(flag) {
                    return Err(invalid(&format!("duplicate option {flag}")));
                }
            } else {
                given.words.push(word);
            }
        }
        if count.contains(&given.words.len()) {
            Ok(given)
        } else {
            Err(given.usage())
        }
    }
    fn usage(&self) -> io::Error {
        invalid(&format!("usage: muxy browser {}", self.usage))
    }
    fn word(&self, index: usize) -> &'a str {
        self.words[index]
    }
    fn optional(&self, index: usize) -> Option<&'a str> {
        self.words.get(index).copied()
    }
    fn value(&self, option: &str) -> Option<&'a str> {
        self.values.get(option).copied()
    }
    fn flag(&self, flag: &str) -> bool {
        self.flags.contains(flag)
    }
    fn choice(&self, index: usize, choices: &[&str]) -> io::Result<&'a str> {
        Some(self.word(index))
            .filter(|word| choices.contains(word))
            .ok_or_else(|| self.usage())
    }
    fn storage(&self, index: usize) -> io::Result<&'a str> {
        match self.optional(index) {
            None => Ok("local"),
            Some(_) => self.choice(index, &["local", "session"]),
        }
    }
}

fn number(text: Option<&str>, name: &str) -> io::Result<Option<u64>> {
    text.map(|text| {
        text.parse()
            .map_err(|_| invalid(&format!("invalid value for {name}")))
    })
    .transpose()
}

fn unknown() -> io::Error {
    invalid("unknown browser command; run muxy browser --help")
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request(words: &[&str]) -> io::Result<(&'static str, Value)> {
        let invocation = invocation(words)?;
        Ok((invocation.verb, Value::Object(invocation.args)))
    }

    const ACTIONS: &[(&str, &str, &str)] = &[
        ("read T", "browser.read", r#"{"tabId":"T"}"#),
        (
            "eval T 1+1",
            "browser.eval",
            r#"{"tabId":"T","script":"1+1"}"#,
        ),
        (
            "click T #go",
            "browser.click",
            r##"{"tabId":"T","selector":"#go"}"##,
        ),
        (
            "type T #q rust",
            "browser.type",
            r##"{"tabId":"T","selector":"#q","text":"rust","submit":false}"##,
        ),
        (
            "type T #q rust --submit",
            "browser.type",
            r##"{"tabId":"T","selector":"#q","text":"rust","submit":true}"##,
        ),
        (
            "fill T #q rust",
            "browser.fill",
            r##"{"tabId":"T","selector":"#q","text":"rust"}"##,
        ),
        (
            "press T Enter",
            "browser.press",
            r#"{"tabId":"T","key":"Enter"}"#,
        ),
        (
            "press T Enter #q",
            "browser.press",
            r##"{"tabId":"T","key":"Enter","selector":"#q"}"##,
        ),
        (
            "select T #s L",
            "browser.select",
            r##"{"tabId":"T","selector":"#s","value":"L"}"##,
        ),
        (
            "hover T #m",
            "browser.hover",
            r##"{"tabId":"T","selector":"#m"}"##,
        ),
        (
            "scroll-into-view T #m",
            "browser.scrollIntoView",
            r##"{"tabId":"T","selector":"#m"}"##,
        ),
        (
            "check T #ok",
            "browser.setChecked",
            r##"{"tabId":"T","selector":"#ok","checked":true}"##,
        ),
        (
            "uncheck T #ok",
            "browser.setChecked",
            r##"{"tabId":"T","selector":"#ok","checked":false}"##,
        ),
        (
            "is T visible #ok",
            "browser.is",
            r##"{"tabId":"T","property":"visible","selector":"#ok"}"##,
        ),
        ("wait T", "browser.wait", r#"{"tabId":"T"}"#),
        (
            "wait T --selector #a --text Done --url-contains /done --function ready --timeout-ms 250",
            "browser.wait",
            r##"{"tabId":"T","selector":"#a","text":"Done","urlContains":"/done","function":"ready","timeoutMs":250}"##,
        ),
        (
            "wait-for T #a",
            "browser.waitFor",
            r##"{"tabId":"T","selector":"#a"}"##,
        ),
        (
            "wait-for T #a 800",
            "browser.waitFor",
            r##"{"tabId":"T","selector":"#a","timeoutMs":800}"##,
        ),
        (
            "get-text T h1",
            "browser.getText",
            r#"{"tabId":"T","selector":"h1"}"#,
        ),
        ("get-html T", "browser.getHTML", r#"{"tabId":"T"}"#),
        (
            "get-html T main",
            "browser.getHTML",
            r#"{"tabId":"T","selector":"main"}"#,
        ),
        (
            "get-value T #q",
            "browser.getValue",
            r##"{"tabId":"T","selector":"#q"}"##,
        ),
        (
            "get-attribute T a href",
            "browser.getAttribute",
            r#"{"tabId":"T","selector":"a","attribute":"href"}"#,
        ),
        (
            "get-count T li",
            "browser.getCount",
            r#"{"tabId":"T","selector":"li"}"#,
        ),
        (
            "find T role button",
            "browser.find",
            r#"{"tabId":"T","kind":"role","value":"button"}"#,
        ),
        ("snapshot T", "browser.snapshot", r#"{"tabId":"T"}"#),
        (
            "snapshot T form",
            "browser.snapshot",
            r#"{"tabId":"T","selector":"form"}"#,
        ),
        ("screenshot T", "browser.screenshot", r#"{"tabId":"T"}"#),
        (
            "storage get T k",
            "browser.storage.get",
            r#"{"tabId":"T","key":"k","kind":"local"}"#,
        ),
        (
            "storage set T k v session",
            "browser.storage.set",
            r#"{"tabId":"T","key":"k","value":"v","kind":"session"}"#,
        ),
        (
            "storage clear T",
            "browser.storage.clear",
            r#"{"tabId":"T","kind":"local"}"#,
        ),
    ];

    #[test]
    fn every_action_sends_its_verb_and_arguments() -> Result<(), Box<dyn std::error::Error>> {
        for (line, verb, args) in ACTIONS {
            let words: Vec<_> = line.split(' ').collect();
            let args: Value = serde_json::from_str(args)?;
            assert_eq!(request(&words)?, (*verb, args), "{line}");
        }
        Ok(())
    }

    #[test]
    fn replies_print_by_action_and_waits_get_their_time() -> io::Result<()> {
        for (words, output) in [
            (vec!["read", "T"], Output::Page),
            (vec!["read", "T", "--json"], Output::Json),
            (vec!["eval", "T", "1"], Output::Json),
            (vec!["screenshot", "T"], Output::Screenshot),
            (
                vec!["screenshot", "T", "--out", "a.png"],
                Output::Screenshot,
            ),
        ] {
            assert_eq!(invocation(&words)?.output, output, "{words:?}");
        }
        assert_eq!(invocation(&["screenshot", "T"])?.out, None);
        let saved = invocation(&["screenshot", "--out", "shots/a.png", "T"])?;
        assert!(
            saved
                .out
                .as_deref()
                .is_some_and(|out| out.is_absolute() && out.ends_with("shots/a.png"))
        );
        assert!(!saved.args.contains_key("out"));
        for (words, extra_time) in [
            (vec!["click", "T", "#a"], Duration::ZERO),
            (vec!["screenshot", "T"], SCREENSHOT_TIME),
            (vec!["wait", "T"], DEFAULT_WAIT),
            (
                vec!["wait", "T", "--timeout-ms", "100"],
                Duration::from_millis(100),
            ),
            (vec!["wait-for", "T", "#a"], DEFAULT_WAIT),
            (vec!["wait-for", "T", "#a", "90000"], automation::MAX_WAIT),
        ] {
            assert_eq!(invocation(&words)?.extra_time, extra_time, "{words:?}");
        }
        Ok(())
    }

    #[test]
    fn options_go_anywhere_and_only_known_ones_count() -> io::Result<()> {
        assert_eq!(
            request(&["wait", "--timeout-ms", "100", "T", "--selector", "#a"])?,
            request(&["wait", "T", "--selector", "#a", "--timeout-ms", "100"])?
        );
        assert_eq!(
            request(&["type", "--submit", "T", "#q", "rust"])?,
            request(&["type", "T", "#q", "rust", "--submit"])?
        );
        assert_eq!(
            request(&["eval", "T", "-1"])?,
            ("browser.eval", json!({"tabId": "T", "script": "-1"}))
        );
        assert_eq!(
            request(&["eval", "T", "--", "--help"])?,
            ("browser.eval", json!({"tabId": "T", "script": "--help"}))
        );
        assert_eq!(
            request(&["type", "T", "#q", "--", "--submit"])?,
            (
                "browser.type",
                json!({"tabId": "T", "selector": "#q", "text": "--submit", "submit": false})
            )
        );
        assert_eq!(
            request(&["wait", "T", "--text", "--selector"])?,
            ("browser.wait", json!({"tabId": "T", "text": "--selector"}))
        );
        Ok(())
    }

    #[test]
    fn wrong_arguments_name_the_usage() {
        for words in [
            vec!["click", "T"],
            vec!["frobnicate", "T"],
            vec!["storage"],
            vec!["read"],
            vec!["is", "T", "shiny", "#a"],
            vec!["find", "T", "css", "#a"],
            vec!["storage", "get", "T", "k", "disk"],
            vec!["wait-for", "T", "#a", "soon"],
            vec!["wait", "T", "--timeout-ms", "-5"],
            vec!["wait", "T", "--text", "a", "--text", "b"],
            vec!["type", "T", "#q", "a", "--submit", "--submit"],
        ] {
            assert!(invocation(&words).is_err(), "{words:?}");
        }
    }
}
