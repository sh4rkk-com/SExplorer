use super::score;

fn best<'a>(query: &str, texts: &[&'a str]) -> Option<&'a str> {
    texts
        .iter()
        .filter_map(|text| score(query, text).map(|score| (score, *text)))
        .max_by_key(|(score, _)| *score)
        .map(|(_, text)| text)
}

#[test]
fn starts_beat_words_beat_middles_beat_scattered_letters() {
    let texts = ["d-o-w-n", "slowdown", "count down", "down", "downloads"];
    assert_eq!(best("down", &texts), Some("down"));
    assert_eq!(best("down", &texts[..3]), Some("count down"));
    assert_eq!(best("down", &texts[..2]), Some("slowdown"));
    assert_eq!(best("down", &texts[..1]), Some("d-o-w-n"));
}

#[test]
fn every_word_counts_in_any_order_and_case() {
    assert!(score("tab NEW", "New tab").is_some());
    assert!(score("new tabx", "New tab").is_none());
    assert!(score("ÉTÉ", "été 2026").is_some());
    assert!(score("", "anything").is_some());
}

#[test]
fn first_letters_find_long_names_but_stray_letters_do_not() {
    assert!(score("dct", "Duplicate current tab").is_some());
    assert!(score("dt", "a document with very many letters in it").is_none());
}
