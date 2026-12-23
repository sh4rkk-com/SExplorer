/* Explorer's order for names, as bytes that compare in that order: signs, then numbers by
value, then letters without regard to case, and accents only to tell equal names apart. */
pub fn name_sort_key(name: &str) -> Vec<u8> {
    const SIGN: u8 = 1;
    const NUMBER: u8 = 2;
    const LETTER: u8 = 3;
    let mut key = Vec::with_capacity(name.len() * 2 + 2);
    let mut chars = name.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch.is_ascii_digit() {
            let mut digits = String::from(ch);
            while let Some(digit) = chars.next_if(char::is_ascii_digit) {
                digits.push(digit);
            }
            let digits = digits.trim_start_matches('0');
            key.push(NUMBER);
            key.extend((digits.len() as u16).to_be_bytes());
            key.extend(digits.bytes());
            continue;
        }
        for ch in ch.to_lowercase() {
            let base = without_accent(ch);
            key.push(if base.is_alphabetic() { LETTER } else { SIGN });
            key.extend(&(base as u32).to_be_bytes()[1..]);
        }
    }
    key.push(0);
    key.extend(name.to_lowercase().bytes());
    key
}

fn without_accent(ch: char) -> char {
    match ch {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' | 'ð' => 'd',
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' | 'ħ' => 'h',
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => 's',
        'ţ' | 'ť' | 'ŧ' | 'ț' => 't',
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        other => other,
    }
}
