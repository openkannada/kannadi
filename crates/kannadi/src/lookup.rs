//! Longest-prefix lookup over string keys, shared by the transliteration schemes and
//! the legacy glyph table.

/// Keys are kept in a trie, so [`Lookup::longest_match`], which runs once per input
/// character, reads each character once.
pub(crate) struct Lookup<T> {
    keys: Vec<String>,
    values: Vec<T>,
    /// Node 0 is the root, which holds the empty key's value; `longest_match`
    /// never reports it.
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
            keys: Vec::new(),
            values: Vec::new(),
            nodes: vec![Node::default()],
            latin1: Box::new([0; 256]),
        }
    }

    pub(crate) fn insert(&mut self, key: impl Into<String>, value: T) {
        let key = key.into();
        let mut node = 0;
        for c in key.chars() {
            node = match self.child(node, c) {
                Some(child) => child,
                None => self.add_child(node, c),
            };
        }
        match self.nodes[node].value {
            Some(i) => self.values[i as usize] = value,
            None => {
                self.nodes[node].value = Some(self.values.len() as u32);
                self.keys.push(key);
                self.values.push(value);
            }
        }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&T> {
        let node = key.chars().try_fold(0, |node, c| self.child(node, c))?;
        self.nodes[node].value.map(|i| &self.values[i as usize])
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> {
        self.keys.iter().map(String::as_str)
    }

    /// The value of the longest key that starts `input`, and that key's length in chars.
    pub(crate) fn longest_match(
        &self,
        input: impl IntoIterator<Item = char>,
    ) -> Option<(&T, usize)> {
        let mut node = 0;
        let mut best = None;
        for (n, c) in input.into_iter().enumerate() {
            let Some(child) = self.child(node, c) else {
                break;
            };
            node = child;
            if let Some(i) = self.nodes[node].value {
                best = Some((&self.values[i as usize], n + 1));
            }
        }
        best
    }

    fn child(&self, node: usize, c: char) -> Option<usize> {
        let child = if node == 0 && (c as u32) < 256 {
            self.latin1[c as usize]
        } else {
            let children = &self.nodes[node].children;
            match children.binary_search_by_key(&c, |&(k, _)| k) {
                Ok(at) => children[at].1,
                Err(_) => 0,
            }
        };
        (child != 0).then_some(child as usize)
    }

    fn add_child(&mut self, node: usize, c: char) -> usize {
        let child = self.nodes.len();
        self.nodes.push(Node::default());
        let children = &mut self.nodes[node].children;
        let at = children.partition_point(|&(k, _)| k < c);
        children.insert(at, (c, child as u32));
        if node == 0 && (c as u32) < 256 {
            self.latin1[c as usize] = child as u32;
        }
        child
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
