#![forbid(unsafe_code)]

use std::mem;
use std::sync::OnceLock;

use crate::layout::{MAX_MATCHES, TextMatch, TextPos};
use folds::BASES;

mod folds;

const FOLDS_LEN: usize = 0x2100;
const SKIPPED: u32 = 0;
const SPACE: u32 = ' ' as u32;
static FOLDS: [OnceLock<Box<[u16]>>; 2] = [const { OnceLock::new() }; 2];

#[rustfmt::skip]
pub struct Matcher {
    folds          : &'static [u16],
    keeps_capitals : bool,
    needle         : Vec<u32>,
    /// For each length of the needle, how many of its last letters start the needle again (Knuth, Morris, Pratt).
    borders        : Vec<usize>,
    places         : Vec<TextPos>,
    read           : usize,
    matched        : usize,
    is_after_space : bool,
}

impl Matcher {
    pub fn new(query: &str, keeps_capitals: bool) -> Option<Self> {
        let mut matcher = Self {
            folds: FOLDS[usize::from(keeps_capitals)].get_or_init(|| build_folds(keeps_capitals)),
            keeps_capitals,
            needle: Vec::new(),
            borders: Vec::new(),
            places: Vec::new(),
            read: 0,
            matched: 0,
            is_after_space: false,
        };
        let mut needle: Vec<u32> = (query.chars())
            .map(|ch| matcher.fold(ch))
            .filter(|&code| code != SKIPPED)
            .collect();
        needle.dedup_by(|code, before| [*code, *before] == [SPACE; 2]);
        let mut borders = vec![0; needle.len()];
        let mut border = 0;
        for at in 1..needle.len() {
            while border > 0 && needle[at] != needle[border] {
                border = borders[border - 1];
            }
            border += usize::from(needle[at] == needle[border]);
            borders[at] = border;
        }
        matcher.places = vec![TextPos::default(); needle.len()];
        matcher.needle = needle;
        matcher.borders = borders;
        (!matcher.needle.is_empty()).then_some(matcher)
    }

    pub fn restart(&mut self) {
        self.matched = 0;
        self.is_after_space = false;
    }

    /// Reads the text of the element `element_index` after the texts pushed since the last `restart`, until `matches`
    /// has `MAX_MATCHES`.
    pub fn push_text(&mut self, element_index: usize, text: &str, matches: &mut Vec<TextMatch>) {
        let first = self.needle[0];
        for (byte_offset, ch) in text.char_indices() {
            let code = self.fold(ch);
            // @PERF Most letters end here, one read of the table and one compare for each
            if self.matched == 0 && code != first {
                self.is_after_space = code == SPACE || (code == SKIPPED && self.is_after_space);
                continue;
            }
            if code == SKIPPED || (mem::replace(&mut self.is_after_space, code == SPACE) && code == SPACE) {
                continue;
            }
            while self.matched > 0 && self.needle[self.matched] != code {
                self.matched = self.borders[self.matched - 1];
            }
            let slot = self.read % self.places.len();
            self.places[slot] = TextPos {
                element_index,
                byte_offset,
            };
            self.read += 1;
            self.matched += usize::from(self.needle[self.matched] == code);
            if self.matched < self.needle.len() {
                continue;
            }
            let rest = &text[byte_offset + ch.len_utf8()..];
            matches.push(TextMatch {
                start: self.places[self.read % self.places.len()],
                end: TextPos {
                    element_index,
                    byte_offset: text.len() - rest.trim_start_matches(is_accent).len(),
                },
            });
            if matches.len() == MAX_MATCHES {
                return;
            }
            self.matched = 0;
        }
    }

    #[inline]
    fn fold(&self, ch: char) -> u32 {
        match self.folds.get(ch as usize) {
            Some(&code) => code.into(),
            None if self.keeps_capitals || ('\u{3000}'..='\u{D7FF}').contains(&ch) => ch as u32,
            None => ch.to_lowercase().next().unwrap_or(ch) as u32,
        }
    }
}

fn build_folds(keeps_capitals: bool) -> Box<[u16]> {
    (0..FOLDS_LEN as u32)
        .filter_map(char::from_u32)
        .map(|ch| fold_letter(ch, keeps_capitals))
        .collect()
}

fn is_accent(ch: char) -> bool {
    matches!(ch, '\u{300}'..='\u{36F}')
}

fn fold_letter(ch: char, keeps_capitals: bool) -> u16 {
    let folded = match ch {
        '\u{AD}' | '\u{200B}'..='\u{200F}' => '\0',
        _ if is_accent(ch) => '\0',
        '\t' | '\u{A0}' => ' ',
        '\u{2018}' | '\u{2019}' => '\'',
        '\u{201C}' | '\u{201D}' => '"',
        'ς' => 'σ',
        'İ' if keeps_capitals => 'I',
        _ => {
            let small = ch.to_lowercase().next().unwrap_or(ch);
            let found = BASES.binary_search_by_key(&(small as u16), |pair| pair.0);
            match found.ok().and_then(|at| char::from_u32(BASES[at].1.into())) {
                Some(base) if keeps_capitals && small != ch => base.to_uppercase().next().unwrap_or(base),
                Some(base) => base,
                None if keeps_capitals => ch,
                None => small,
            }
        }
    };
    folded as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    // Catches a letter that folds apart from its accents or its capital, an accent left out of the end of a match, a
    // run of spaces that counts more than once, a match across a line break, a border that skips an overlapping start,
    // and a match lost between two runs
    #[test]
    fn a_query_finds_its_word_in_the_runs_of_a_text() {
        #[rustfmt::skip]
        let rows: [(&str, bool, &[&str], &[&str]); 14] = [
            ("αναζητησης",  false, &["Η ΑΝΑΖΗΤΗΣΗΣ, αναζή\u{AD}τησης"], &["ΑΝΑΖΗΤΗΣΗΣ", "αναζή\u{AD}τησης"]),
            ("Α\u{301}Σ",   false, &["ας, Άσ, α\u{301}σ\u{301}"],        &["ας", "Άσ", "α\u{301}σ\u{301}"]),
            ("ΐ",           false, &["ι ϊ Ϊ"],                           &["ι", "ϊ", "Ϊ"]),
            ("Istanbul",    true,  &["İstanbul"],                        &["İstanbul"]),
            ("ΉΣ",          true,  &["ής ΗΣ Ής"],                        &["ΗΣ"]),
            ("don't \"a\"", false, &["Don\u{2019}t \u{201C}A\u{201D}"],  &["Don\u{2019}t \u{201C}A\u{201D}"]),
            ("a  b",        false, &["a \t\u{A0} b, a\nb"],              &["a \t\u{A0} b"]),
            (" b",          false, &["a  b"],                            &["  b"]),
            ("a b",         false, &["a \nb a b"],                       &["a b"]),
            ("aab",         false, &["aaab"],                            &["aab"]),
            ("abab",        false, &["ababab"],                          &["abab"]),
            ("bold link",   false, &["a bo", "ld ", " li", "nk"],        &["bold  link"]),
            ("文字",         false, &["查找文字。"],                        &["文字"]),
            ("\u{301}",     false, &["a\u{301}"],                        &[]),
        ];
        for (query, keeps_capitals, runs, expected) in rows {
            let mut matches = Vec::new();
            if let Some(mut matcher) = Matcher::new(query, keeps_capitals) {
                for (index, run) in runs.iter().enumerate() {
                    matcher.push_text(index, run, &mut matches);
                }
            }
            let joined = runs.concat();
            let place = |pos: TextPos| runs[..pos.element_index].concat().len() + pos.byte_offset;
            let found: Vec<&str> = (matches.iter())
                .map(|found| &joined[place(found.start)..place(found.end)])
                .collect();
            assert_eq!(found, expected, "{query:?} in {runs:?}");
        }
    }
}
