//! Apply the character inclusion table published with NDLOCR-Lite 2.0.0.
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Default)]
struct Mapping {
    singles: HashMap<char, &'static str>,
    pairs: HashMap<(char, char), &'static str>,
}

static MAPPING: LazyLock<Mapping> = LazyLock::new(|| {
    let mut mapping = Mapping::default();
    for line in include_str!("data/character-inclusion.tsv").lines() {
        let (source, target) = line.split_once('\t').expect("fixed inclusion table row");
        let mut chars = source.chars();
        match (chars.next(), chars.next(), chars.next()) {
            (Some(first), None, None) => assert!(mapping.singles.insert(first, target).is_none()),
            (Some(first), Some(second), None) => {
                assert!(mapping.pairs.insert((first, second), target).is_none());
            }
            _ => unreachable!("fixed inclusion table uses one or two scalar values per key"),
        }
    }
    mapping
});

/// Apply the upstream longest-match replacement, then translate single characters once.
pub fn apply_character_inclusion(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    let mut output = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(first) = chars.next() {
        if let Some(&second) = chars.peek()
            && let Some(replacement) = MAPPING.pairs.get(&(first, second))
        {
            chars.next();
            for ch in replacement.chars() {
                push_single(&mut output, ch);
            }
        } else {
            push_single(&mut output, first);
        }
    }
    output
}

fn push_single(output: &mut String, ch: char) {
    if let Some(replacement) = MAPPING.singles.get(&ch) {
        output.push_str(replacement);
    } else {
        output.push(ch);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn pinned_release_has_all_mappings() {
        assert_eq!(super::MAPPING.singles.len(), 4853);
        assert_eq!(super::MAPPING.pairs.len(), 52);
    }
}
