/* Finding an entry from a few letters of it, as the go-to box does: every word that was
typed has to be in the text, best at the start of a word, or at least its letters in order. */

const AT_START: i32 = 100;
const AT_WORD: i32 = 80;
const INSIDE: i32 = 50;
const SCATTERED: i32 = 20;
/* Scattered letters say little about long texts. */
const SCATTERED_SPAN: usize = 3;

fn lower(text: &str) -> Vec<char> {
    text.chars()
        .map(|letter| letter.to_lowercase().next().unwrap_or(letter))
        .collect()
}

fn starts_word(text: &[char], at: usize) -> bool {
    at == 0 || !text[at - 1].is_alphanumeric()
}

fn score_word(word: &[char], text: &[char]) -> Option<i32> {
    let whole = text
        .windows(word.len())
        .enumerate()
        .filter(|(_, part)| *part == word)
        .map(|(at, _)| match at {
            0 => AT_START,
            at if starts_word(text, at) => AT_WORD,
            _ => INSIDE,
        })
        .max();
    if whole.is_some() {
        return whole;
    }
    let mut at = text.iter().position(|letter| *letter == word[0])?;
    let first = at;
    let mut starts = i32::from(starts_word(text, at));
    for letter in &word[1..] {
        at += 1 + text[at + 1..].iter().position(|other| other == letter)?;
        starts += i32::from(starts_word(text, at));
    }
    let every_start = starts as usize == word.len();
    (every_start || at - first < word.len() * SCATTERED_SPAN).then_some(SCATTERED + starts * 5)
}

/* How well `text` answers `query`; None when it does not. Of equal ones the shorter wins. */
pub fn score(query: &str, text: &str) -> Option<i32> {
    let text = lower(text);
    let mut total = 0;
    for word in query.split_whitespace() {
        total += score_word(&lower(word), &text)?;
    }
    Some(total * 10 - text.len().min(200) as i32)
}

#[cfg(test)]
#[path = "../../tests/unit/fuzzy.rs"]
mod tests;
