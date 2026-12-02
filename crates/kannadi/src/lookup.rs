//! Longest-prefix lookup over string keys, shared by the transliteration schemes and
//! the legacy glyph table.

use std::collections::HashMap;

/// Keys are kept in a trie for [`Lookup::longest_match`], which runs once per input
/// character, and in a map for exact lookups.
pub(crate) struct Lookup<T> {
    entries: HashMap<String, usize>,
    values: Vec<T>,
    /// The root is node 0 and never holds a value, so the empty key never matches.
    nodes: Vec<Node>,
    /// The root's child for each character below U+0100, or 0; most keys start there.
    latin1: Box<[u32; 256]>,
}

#[derive(Default)]
struct Node {
    /// Sorted by character.
    children: Vec<(char, u32)>,
    value: Option<u32>,
}

impl<T> Lookup<T> {
    pub(crate) fn new() -> Self {
        Lookup {
            entries: HashMap::new(),
            values: Vec::new(),
            nodes: vec![Node::default()],
            latin1: Box::new([0; 256]),
        }
    }

    pub(crate) fn insert(&mut self, key: impl Into<String>, value: T) {
        let key = key.into();
        if let Some(&i) = self.entries.get(&key) {
            self.values[i] = value;
            return;
        }
        let index = self.values.len();
        self.values.push(value);
        let mut node = 0;
        for c in key.chars() {
            node = match self.nodes[node]
                .children
                .binary_search_by_key(&c, |&(k, _)| k)
            {
                Ok(at) => self.nodes[node].children[at].1 as usize,
                Err(at) => {
                    let child = self.nodes.len();
                    self.nodes.push(Node::default());
                    self.nodes[node].children.insert(at, (c, child as u32));
                    if node == 0 && (c as u32) < 256 {
                        self.latin1[c as usize] = child as u32;
                    }
                    child
                }
            };
        }
        if node != 0 {
            self.nodes[node].value = Some(index as u32);
        }
        self.entries.insert(key, index);
    }

    pub(crate) fn get(&self, key: &str) -> Option<&T> {
        self.entries.get(key).map(|&i| &self.values[i])
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    /// The value of the longest key that starts `input`, and that key's length in chars.
    pub(crate) fn longest_match(
        &self,
        input: impl IntoIterator<Item = char>,
    ) -> Option<(&T, usize)> {
        let mut node = &self.nodes[0];
        let mut best = None;
        for (n, c) in input.into_iter().enumerate() {
            let child = if n == 0 && (c as u32) < 256 {
                self.latin1[c as usize]
            } else {
                match node.children.binary_search_by_key(&c, |&(k, _)| k) {
                    Ok(at) => node.children[at].1,
                    Err(_) => 0,
                }
            };
            if child == 0 {
                break;
            }
            node = &self.nodes[child as usize];
            if let Some(i) = node.value {
                best = Some((&self.values[i as usize], n + 1));
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longest_key_wins() {
        let mut l = Lookup::new();
        l.insert("k", 1);
        l.insert("kh", 2);
        l.insert("khx", 3);
        assert_eq!(l.longest_match("khaa".chars()), Some((&2, 2)));
        assert_eq!(l.longest_match("k".chars()), Some((&1, 1)));
        assert_eq!(l.longest_match("a".chars()), None);
        assert_eq!(l.longest_match("".chars()), None);
    }

    #[test]
    fn a_key_inserted_again_takes_the_new_value() {
        let mut l = Lookup::new();
        l.insert("kh", 1);
        l.insert("kh", 2);
        assert_eq!(l.longest_match("kha".chars()), Some((&2, 2)));
        assert_eq!(l.get("kh"), Some(&2));
        assert_eq!(l.keys().count(), 1);
    }

    #[test]
    fn keys_match_whatever_their_first_character() {
        let mut l = Lookup::new();
        for (i, key) in [
            "\u{0}",
            "\u{FF}",
            "\u{FF}\u{100}",
            "\u{100}",
            "\u{2019}x",
            "ಕ",
        ]
        .into_iter()
        .enumerate()
        {
            l.insert(key, i);
        }
        assert_eq!(l.longest_match("\u{0}a".chars()), Some((&0, 1)));
        assert_eq!(l.longest_match("\u{FF}\u{100}".chars()), Some((&2, 2)));
        assert_eq!(l.longest_match("\u{FF}\u{2019}".chars()), Some((&1, 1)));
        assert_eq!(l.longest_match("\u{100}".chars()), Some((&3, 1)));
        assert_eq!(l.longest_match("\u{2019}x".chars()), Some((&4, 2)));
        assert_eq!(l.longest_match("\u{2019}".chars()), None);
        assert_eq!(l.longest_match("ಕ".chars()), Some((&5, 1)));
        assert_eq!(l.longest_match("\u{FE}".chars()), None);
    }

    #[test]
    fn the_empty_key_never_matches() {
        let mut l = Lookup::new();
        l.insert("", 1);
        assert_eq!(l.get(""), Some(&1));
        assert_eq!(l.longest_match("a".chars()), None);
    }
}
