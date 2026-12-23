/* Windows' own order for names, as bytes that compare in that order: numbers by value,
accents and case in your language's way. Comparing keys, unlike comparing the names pair by
pair, can never contradict itself, which Rust's sort insists on. */
pub fn name_sort_key(name: &str) -> Vec<u8> {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::Globalization::{
        LCMAP_SORTKEY, LCMapStringEx, NORM_IGNORECASE, NORM_IGNOREKANATYPE, NORM_IGNOREWIDTH,
        SORT_DIGITSASNUMBERS,
    };
    use windows::core::PCWSTR;

    let wide: Vec<u16> = name.encode_utf16().collect();
    let flags = LCMAP_SORTKEY
        | NORM_IGNORECASE.0
        | NORM_IGNOREKANATYPE.0
        | NORM_IGNOREWIDTH.0
        | SORT_DIGITSASNUMBERS.0;
    let convert = |buffer: Option<&mut [u16]>| unsafe {
        LCMapStringEx(PCWSTR::null(), flags, &wide, buffer, None, None, LPARAM(0))
    };
    /* For sort keys both sizes count bytes, though the buffer is typed as text. */
    let mut buffer = vec![0u16; convert(None).max(0) as usize];
    let written = if buffer.is_empty() {
        0
    } else {
        convert(Some(&mut buffer))
    };
    if written <= 0 {
        return name.to_lowercase().into_bytes();
    }
    let mut key: Vec<u8> = buffer.iter().flat_map(|pair| pair.to_le_bytes()).collect();
    key.truncate(written as usize);
    key
}
