// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! This module owns the small YAML subset that study frontmatter uses.
//!
//! A full YAML crate would change `Cargo.lock`, which the Edict provider
//! generator corpus pins, so the study check reads only this subset:
//!
//! - top-level `key: value` pairs, where a value is a plain or quoted scalar
//!   or a flow list (`[a, b]`, `[]`);
//! - `key:` followed by a block list of two-space-indented `- item` lines;
//! - block list items that are mappings: `- name: x` followed by lines
//!   indented to the item's first key (`    revision: y`).
//!
//! Anything else is a parse error, reported as a frontmatter problem.

/// A parsed frontmatter value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Node {
    /// A plain or quoted scalar.
    Text(String),
    /// A flow or block list.
    List(Vec<Node>),
    /// A mapping, in source order.
    Map(Mapping),
}

/// A mapping in source order with unique keys.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Mapping {
    entries: Vec<(String, Node)>,
}

impl Mapping {
    /// The value for `key`, if present.
    pub(crate) fn get(&self, key: &str) -> Option<&Node> {
        self.entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, node)| node)
    }

    /// True when `key` is present.
    pub(crate) fn contains_key(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Keys in source order.
    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(name, _)| name.as_str())
    }

    fn insert(&mut self, key: String, node: Node, line: usize) -> Result<(), String> {
        if self.contains_key(&key) {
            return Err(format!("line {line}: duplicate key `{key}`"));
        }
        self.entries.push((key, node));
        Ok(())
    }
}

impl Node {
    /// The scalar text, if this is a scalar.
    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The items, if this is a list.
    pub(crate) fn as_list(&self) -> Option<&[Node]> {
        match self {
            Self::List(items) => Some(items),
            _ => None,
        }
    }

    /// The mapping, if this is a mapping.
    pub(crate) fn as_map(&self) -> Option<&Mapping> {
        match self {
            Self::Map(map) => Some(map),
            _ => None,
        }
    }
}

/// Splits `key: rest` at the first `: ` (or a trailing `:`).
fn split_key(text: &str) -> Option<(&str, &str)> {
    let (key, rest) = match text.split_once(": ") {
        Some(pair) => pair,
        None => (text.strip_suffix(':')?, ""),
    };
    let key = key.trim();
    let plain = !key.is_empty()
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    plain.then_some((key, rest.trim()))
}

/// Parses an inline value: a quoted or plain scalar, or a flow list of them.
fn inline_value(text: &str, line: usize) -> Result<Node, String> {
    if let Some(inner) = text.strip_prefix('[') {
        let inner = inner
            .strip_suffix(']')
            .ok_or_else(|| format!("line {line}: unclosed flow list"))?;
        if inner.trim().is_empty() {
            return Ok(Node::List(Vec::new()));
        }
        return inner
            .split(',')
            .map(|item| scalar(item.trim(), line))
            .collect::<Result<Vec<_>, _>>()
            .map(Node::List);
    }
    scalar(text, line)
}

fn scalar(text: &str, line: usize) -> Result<Node, String> {
    for quote in ['"', '\''] {
        if let Some(inner) = text.strip_prefix(quote) {
            let inner = inner
                .strip_suffix(quote)
                .ok_or_else(|| format!("line {line}: unclosed quote"))?;
            if inner.contains(quote) || inner.contains('\\') {
                return Err(format!("line {line}: escapes are not supported"));
            }
            return Ok(Node::Text(inner.to_owned()));
        }
    }
    if text.is_empty() || text.starts_with(['{', '&', '*', '!', '|', '>', '#']) {
        return Err(format!("line {line}: unsupported value `{text}`"));
    }
    Ok(Node::Text(text.to_owned()))
}

fn indent_of(text: &str) -> usize {
    text.len() - text.trim_start_matches(' ').len()
}

/// Parses the frontmatter text into its top-level mapping.
pub(crate) fn parse(yaml: &str) -> Result<Mapping, String> {
    let lines: Vec<(usize, &str)> = yaml
        .lines()
        .enumerate()
        .map(|(index, text)| (index + 1, text.trim_end()))
        .filter(|(_, text)| !text.is_empty() && !text.trim_start().starts_with('#'))
        .collect();
    if let Some((line, _)) = lines.iter().find(|(_, text)| text.contains('\t')) {
        return Err(format!("line {line}: tabs are not allowed"));
    }
    let mut top = Mapping::default();
    let mut index = 0;
    while let Some(&(line, text)) = lines.get(index) {
        index += 1;
        if indent_of(text) != 0 {
            return Err(format!("line {line}: unexpected indentation"));
        }
        let (key, rest) =
            split_key(text).ok_or_else(|| format!("line {line}: expected `key: value`"))?;
        let node = if rest.is_empty() {
            let (items, next) = block_list(&lines, index)?;
            index = next;
            Node::List(items)
        } else {
            inline_value(rest, line)?
        };
        top.insert(key.to_owned(), node, line)?;
    }
    Ok(top)
}

/// Parses the `- item` lines starting at `start`; returns the items and the
/// index of the first line after the list.
fn block_list(lines: &[(usize, &str)], start: usize) -> Result<(Vec<Node>, usize), String> {
    let mut items = Vec::new();
    let mut index = start;
    while let Some(&(line, text)) = lines.get(index) {
        let indent = indent_of(text);
        if indent == 0 {
            break;
        }
        let item = text
            .trim_start()
            .strip_prefix("- ")
            .ok_or_else(|| format!("line {line}: expected a `- ` list item"))?;
        index += 1;
        if let Some((key, rest)) = split_key(item).filter(|(_, rest)| !rest.is_empty()) {
            if !item.starts_with(['"', '\'']) {
                let mut map = Mapping::default();
                map.insert(key.to_owned(), inline_value(rest, line)?, line)?;
                let key_indent = indent + 2;
                while let Some(&(field_line, field)) = lines.get(index) {
                    if indent_of(field) != key_indent {
                        break;
                    }
                    let (name, value) = split_key(field.trim_start())
                        .filter(|(_, value)| !value.is_empty())
                        .ok_or_else(|| format!("line {field_line}: expected `key: value`"))?;
                    map.insert(
                        name.to_owned(),
                        inline_value(value, field_line)?,
                        field_line,
                    )?;
                    index += 1;
                }
                items.push(Node::Map(map));
                continue;
            }
        }
        items.push(scalar(item.trim(), line)?);
    }
    Ok((items, index))
}
