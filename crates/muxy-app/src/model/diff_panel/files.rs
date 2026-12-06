use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Entry {
    Folder {
        path: String,
        name: String,
        depth: usize,
        open: bool,
    },
    File {
        index: usize,
        depth: usize,
        name: String,
        folder: String,
    },
}

#[derive(Default)]
struct Folder {
    folders: BTreeMap<String, Folder>,
    files: Vec<(String, usize)>,
}

fn by_name(left: &str, right: &str) -> std::cmp::Ordering {
    left.to_lowercase()
        .cmp(&right.to_lowercase())
        .then_with(|| left.cmp(right))
}

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

pub(crate) fn entries(paths: &[String], tree: bool, closed: &HashSet<String>) -> Vec<Entry> {
    if !tree {
        let mut order: Vec<usize> = (0..paths.len()).collect();
        order.sort_by(|left, right| by_name(&paths[*left], &paths[*right]));
        return order
            .into_iter()
            .map(|index| {
                let (folder, name) = split(&paths[index]);
                Entry::File {
                    index,
                    depth: 0,
                    name: name.to_owned(),
                    folder: folder.to_owned(),
                }
            })
            .collect();
    }
    let mut root = Folder::default();
    for (index, path) in paths.iter().enumerate() {
        let (folder, name) = split(path);
        let node = folder
            .split('/')
            .filter(|part| !part.is_empty())
            .fold(&mut root, |node, part| {
                node.folders.entry(part.to_owned()).or_default()
            });
        node.files.push((name.to_owned(), index));
    }
    let mut entries = Vec::new();
    emit(&root, "", 0, closed, &mut entries);
    entries
}

fn emit(node: &Folder, prefix: &str, depth: usize, closed: &HashSet<String>, out: &mut Vec<Entry>) {
    let mut folders: Vec<(&String, &Folder)> = node.folders.iter().collect();
    folders.sort_by(|left, right| by_name(left.0, right.0));
    for (name, child) in folders {
        let (mut name, mut child) = (name.clone(), child);
        while child.files.is_empty() && child.folders.len() == 1 {
            let Some((next, grandchild)) = child.folders.iter().next() else {
                break;
            };
            name = format!("{name}/{next}");
            child = grandchild;
        }
        let path = format!("{prefix}{name}");
        let open = !closed.contains(&path);
        out.push(Entry::Folder {
            path: path.clone(),
            name,
            depth,
            open,
        });
        if open {
            emit(child, &format!("{path}/"), depth + 1, closed, out);
        }
    }
    let mut files = node.files.clone();
    files.sort_by(|left, right| by_name(&left.0, &right.0));
    out.extend(files.into_iter().map(|(name, index)| Entry::File {
        index,
        depth,
        name,
        folder: prefix.trim_end_matches('/').to_owned(),
    }));
}

pub(crate) fn order(paths: &[String], tree: bool) -> Vec<usize> {
    entries(paths, tree, &HashSet::new())
        .into_iter()
        .filter_map(|entry| match entry {
            Entry::File { index, .. } => Some(index),
            Entry::Folder { .. } => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .map(|entry| match entry {
                Entry::Folder {
                    name, depth, open, ..
                } => format!(
                    "{}{name}/{}",
                    "  ".repeat(*depth),
                    if *open { "" } else { "+" }
                ),
                Entry::File { depth, name, .. } => format!("{}{name}", "  ".repeat(*depth)),
            })
            .collect()
    }

    #[test]
    fn the_tree_compacts_single_child_folders_hides_closed_ones_and_ignores_case() {
        let paths: Vec<String> = [
            "src/lib.rs",
            "web/app.ts",
            "src/utils/strings.rs",
            "assets/data.bin",
            "README.md",
            "deep/a/b/c.txt",
        ]
        .map(str::to_owned)
        .into();

        assert_eq!(
            shape(&entries(&paths, true, &HashSet::new())),
            [
                "assets/",
                "  data.bin",
                "deep/a/b/",
                "  c.txt",
                "src/",
                "  utils/",
                "    strings.rs",
                "  lib.rs",
                "web/",
                "  app.ts",
                "README.md",
            ]
        );
        assert_eq!(
            shape(&entries(&paths, true, &HashSet::from(["src".to_owned()]))),
            [
                "assets/",
                "  data.bin",
                "deep/a/b/",
                "  c.txt",
                "src/+",
                "web/",
                "  app.ts",
                "README.md",
            ]
        );
        assert_eq!(order(&paths, true), [3, 5, 2, 0, 1, 4]);
        assert_eq!(order(&paths, false), [3, 5, 4, 0, 2, 1]);
        let mixed: Vec<String> = ["Build/b.rs", "a/z.rs", "a/Y.rs"].map(str::to_owned).into();
        assert_eq!(
            shape(&entries(&mixed, true, &HashSet::new())),
            ["a/", "  Y.rs", "  z.rs", "Build/", "  b.rs"]
        );
    }
}
