#!/bin/bash
set -eu
dir=${1:?usage: diff-fixture.sh DIR}
rm -rf "$dir" && mkdir -p "$dir"
dir=$(cd "$dir" && pwd -P)
export GIT_AUTHOR_NAME=Fixture GIT_AUTHOR_EMAIL=fixture@example.com
export GIT_COMMITTER_NAME=Fixture GIT_COMMITTER_EMAIL=fixture@example.com
export GIT_AUTHOR_DATE="2026-01-01T12:00:00Z" GIT_COMMITTER_DATE="2026-01-01T12:00:00Z"
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
git() { command git -c commit.gpgsign=false -c core.autocrlf=false -c init.defaultBranch=develop "$@"; }

write() { python3 -I - "$@" <<'PY'
import struct, sys, zlib
from pathlib import Path

stage, root = sys.argv[1], Path(sys.argv[2])

def put(path, text):
    target = root / path
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_bytes(text if isinstance(text, bytes) else text.encode())

def png(width, height, pixel):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
    rows = b"".join(b"\0" + b"".join(bytes(pixel(x, y)) for x in range(width)) for y in range(height))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b"")

def disc(x, y):
    return (210, 60, 60) if (x - 32) ** 2 + (y - 24) ** 2 < 400 else (245, 245, 245)

def stripes(x, y):
    return (60, 160, 90) if (x + y) // 10 % 2 else (240, 220, 120)

moved = """fn checksum(bytes: &[u8]) -> u32 {
    let mut sum = 0u32;
    for byte in bytes {
        sum = sum.wrapping_mul(31).wrapping_add(u32::from(*byte));
    }
    sum
}
"""
body = [
    "pub struct Config {",
    "    pub name: String,",
    "    pub retries: u32,",
    "    pub verbose: bool,",
    "}",
    "",
    "impl Config {",
    "    pub fn new(name: &str) -> Self {",
    "        Self { name: name.to_owned(), retries: 3, verbose: false }",
    "    }",
    "",
    "    pub fn with_retries(mut self, retries: u32) -> Self {",
    "        self.retries = retries;",
    "        self",
    "    }",
    "",
    "    pub fn describe(&self) -> String {",
    "        format!(\"{} retries {} times\", self.name, self.retries)",
    "    }",
    "}",
    "",
    "pub fn parse_line(line: &str) -> Option<(String, String)> {",
    "    let (key, value) = line.split_once('=')?;",
    "    Some((key.trim().to_owned(), value.trim().to_owned()))",
    "}",
    "",
    "pub fn total(values: &[u64]) -> u64 {",
    "    values.iter().sum()",
    "}",
]
new_body = list(body)
new_body[2] = "    pub attempts: u32,"
new_body[8] = "        Self { name: name.to_owned(), attempts: 5, verbose: false }"
new_body[11:15] = [
    "    pub fn with_attempts(mut self, attempts: u32) -> Self {",
    "        self.attempts = attempts;",
    "        self",
    "    }",
]
new_body[17] = "        format!(\"{} retries {} times\", self.name, self.attempts)"
new_body[22:24] = [
    "    let (key, value) = line.split_once(':')?;",
    "    let key = key.trim();",
    "    if key.is_empty() {",
    "        return None;",
    "    }",
    "    Some((key.to_owned(), value.trim().to_owned()))",
]
new_body[-3:] = ["pub fn total(values: &[u64]) -> u64 {", "    values.iter().copied().sum()", "}"]
del new_body[3]

ts_middle = "".join(f"export function helper{n}(value: number): number {{ return value + {n}; }}\n" for n in range(450))
ts_old = "import { render } from './render';\n\nconst title = 'Dashboard';\nconst limit = 10;\n\n" + ts_middle + "\nexport function main(): void {\n  render(title, limit);\n}\n"
ts_new = "import { render, mount } from './render';\n\nconst title = 'Overview';\nconst limit = 25;\n\n" + ts_middle + "\nexport function main(): void {\n  mount(render(title, limit));\n}\n"

py_old = "def area(width, height):\n    return width * height\n\n\ndef label(name):\n    return name.title()\n\n\ndef scale(value, factor):\n    return value * factor\n"
py_new = "def area(width, height):\n\treturn width * height   \n\n\ndef label(name):\n        return name.title()\n\n\ndef scale(value, factor=2):\n    return value * factor\n"

long_old = "".join(f"export const row{n} = [" + ", ".join(f"'item-{n}-{k}'" for k in range(30)) + "];\n" for n in range(6))
long_new = long_old.replace("'item-2-17'", "'changed-2-17'").replace("'item-4-3'", "'item-4-three'")

engine_steps = "".join(f"        total += self.speed * {n};\n" for n in range(40))
engine_old = "pub struct Engine {\n    pub speed: u32,\n}\n\nimpl Engine {\n    pub fn run(&self) -> u32 {\n        let mut total = 0;\n" + engine_steps + "        total\n    }\n}\n"
engine_new = engine_old.replace("let mut total = 0;", "let mut total = self.speed;").replace("        total\n", "        total.min(u32::MAX / 2)\n")

gen_old = "".join(f"export const OLD_{n} = {n};\n" for n in range(10000))
gen_new = "".join(f"export const NEW_{n} = {n * 2};\n" for n in range(10000))
routes_old = "".join(f"export const route{n} = '/old/{n}';\n" for n in range(600))
routes_new = "".join(f"export const path{n} = '/new/{n * 7}';\n" for n in range(700))
handlers_old = "".join(f"export const handler{n} = '/old/{n}';\n" for n in range(8000))
handlers_new = "".join(f"export const endpoint{n} = '/new/{n * 7}';\n" for n in range(9000))

if stage == "many":
    for n in range(200):
        put(f"many/part{n // 20:02}/module_{n:03}.rs", f"pub fn value_{n}() -> u32 {{\n    {n * 3 + 1}\n}}\n")
    raise SystemExit

if stage == "base":
    put("src/lib.rs", moved + "\n" + "\n".join(body) + "\n")
    put("web/app.ts", ts_old)
    put("tools/format.py", py_old)
    put("src/engine.rs", engine_old)
    put("src/old_module.rs", "pub fn legacy() -> u8 {\n    7\n}\n")
    put("src/utils/helpers.rs", "pub fn shout(text: &str) -> String {\n    text.to_uppercase()\n}\n\npub fn whisper(text: &str) -> String {\n    text.to_lowercase()\n}\n")
    put("assets/data.bin", bytes(range(256)) * 4)
    put("assets/logo.png", png(64, 48, disc))
    put("web/long.js", long_old)
    put("config.json", '{\n  "name": "fixture",\n  "version": "1.0.0",\n  "private": true\n}\n')
    put("README.md", "# Fixture\n\nA repository for the diff panel check.\n\n- one\n- two\n")
    put("gen/schema.ts", gen_old)
    put("gen/routes.ts", routes_old)
    put("gen/handlers.ts", handlers_old)
    put("docs/guide.md", "# Guide\n\nRead the README first.\n")
    for n in range(200):
        put(f"many/part{n // 20:02}/module_{n:03}.rs", f"pub fn value_{n}() -> u32 {{\n    {n}\n}}\n")
else:
    put("src/lib.rs", "\n".join(new_body) + "\n\n" + moved)
    put("web/app.ts", ts_new)
    put("tools/format.py", py_new)
    put("src/engine.rs", engine_new)
    put("src/added.rs", "pub fn added() -> &'static str {\n    \"new file\"\n}\n")
    put("src/utils/strings.rs", "pub fn shout(text: &str) -> String {\n    text.to_uppercase()\n}\n\npub fn whisper(text: &str) -> String {\n    text.to_lowercase().trim().to_owned()\n}\n")
    put("assets/data.bin", bytes(reversed(range(256))) * 4)
    put("assets/logo.png", png(96, 72, stripes))
    put("assets/icon.png", png(24, 24, lambda x, y: (70, 110, 220) if 4 <= x < 20 and 4 <= y < 20 else (255, 255, 255)))
    put("web/long.js", long_new)
    put("config.json", '{\n  "name": "fixture",\n  "version": "1.1.0",\n  "private": true,\n  "license": "MIT"\n}\n')
    put("README.md", "# Fixture\n\nA repository for the **diff panel** check.\n\n- one\n- two\n- three\n")
    put("gen/schema.ts", gen_new)
    put("gen/routes.ts", routes_new)
    put("gen/handlers.ts", handlers_new)
PY
}

git init -q "$dir/repo"
write base "$dir/repo"
git -C "$dir/repo" add -A
git -C "$dir/repo" commit -qm "base"
git -C "$dir/repo" worktree add -q -b feature "$dir/feature"
git -C "$dir/repo" worktree add -q -b clean "$dir/clean"
git -C "$dir/repo" worktree add -q -b many "$dir/many"
git -C "$dir/repo" worktree add -q -b locked "$dir/locked"
write many "$dir/many"
git -C "$dir/many" commit -qam "many"
write feature "$dir/feature"
git -C "$dir/feature" rm -q src/old_module.rs src/utils/helpers.rs
git -C "$dir/feature" mv docs/guide.md docs/handbook.md
git -C "$dir/feature" add -A
git -C "$dir/feature" commit -qm "feature"
mkdir -p "$dir/feature/notes" "$dir/plain"
printf 'an untracked note\nwith two lines\n' >"$dir/feature/notes/todo.txt"
printf 'not a repository\n' >"$dir/plain/file.txt"
printf 'unreadable\n' >"$dir/locked/secret.txt"
chmod 000 "$dir/locked/secret.txt"
git init -q -b work "$dir/orphan"
printf 'no branch to compare with\n' >"$dir/orphan/file.txt"
git -C "$dir/orphan" add -A
git -C "$dir/orphan" commit -qm "work"
echo "$dir"
