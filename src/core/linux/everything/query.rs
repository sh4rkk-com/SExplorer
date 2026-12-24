/* The search language of Everything: words that must all appear, | for either, ! for not,
< > to group, "..." for text with spaces, * and ? as wildcards, and functions such as ext:,
size:, dm:, folder: or regex:. */

use super::Options;
use super::index::{Entry, Index, PathMemory};
use chrono::{Datelike, Duration, Local, NaiveDate, TimeZone};
use memchr::memmem::Finder;
use regex::bytes::{Regex, RegexBuilder};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Everything,
    Audio,
    Compressed,
    Document,
    Executable,
    Folder,
    Picture,
    Video,
}

impl Filter {
    pub const ALL: [Filter; 8] = [
        Filter::Everything,
        Filter::Audio,
        Filter::Compressed,
        Filter::Document,
        Filter::Executable,
        Filter::Folder,
        Filter::Picture,
        Filter::Video,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Filter::Everything => "Everything",
            Filter::Audio => "Audio",
            Filter::Compressed => "Compressed",
            Filter::Document => "Document",
            Filter::Executable => "Executable",
            Filter::Folder => "Folder",
            Filter::Picture => "Picture",
            Filter::Video => "Video",
        }
    }

    fn extensions(self) -> &'static [&'static str] {
        match self {
            Filter::Audio => &[
                "aac", "ac3", "aif", "aiff", "ape", "au", "flac", "m3u", "m3u8", "m4a", "m4b",
                "mid", "midi", "mka", "mp3", "mpc", "oga", "ogg", "opus", "pls", "ra", "wav",
                "wma", "wv",
            ],
            Filter::Compressed => &[
                "7z", "ace", "arj", "br", "bz2", "cab", "deb", "gz", "gzip", "iso", "jar", "lz",
                "lz4", "lzma", "rar", "rpm", "tar", "tbz2", "tgz", "txz", "tzst", "xz", "z", "zip",
                "zst",
            ],
            Filter::Document => &[
                "c", "chm", "cpp", "csv", "cxx", "doc", "docm", "docx", "dot", "dotx", "epub", "h",
                "hpp", "htm", "html", "hxx", "ini", "java", "json", "lua", "md", "mht", "mhtml",
                "mobi", "odg", "odp", "ods", "odt", "pdf", "potx", "pps", "ppsx", "ppt", "pptm",
                "pptx", "ps", "py", "rs", "rst", "rtf", "sldx", "tex", "thmx", "toml", "txt",
                "vsd", "wpd", "wps", "xls", "xlsb", "xlsm", "xlsx", "xml", "yaml", "yml",
            ],
            Filter::Executable => &[
                "appimage",
                "bat",
                "cmd",
                "com",
                "exe",
                "flatpakref",
                "msi",
                "msp",
                "ps1",
                "run",
                "scr",
                "sh",
            ],
            Filter::Picture => &[
                "ai", "ani", "arw", "avif", "bmp", "cr2", "cr3", "cur", "dng", "eps", "gif",
                "heic", "heif", "ico", "jfif", "jpe", "jpeg", "jpg", "jxl", "nef", "orf", "pcx",
                "png", "psd", "raf", "raw", "rw2", "svg", "tga", "tif", "tiff", "webp", "xcf",
            ],
            Filter::Video => &[
                "3g2", "3gp", "amv", "asf", "avi", "braw", "divx", "flv", "m2ts", "m2v", "m4v",
                "mkv", "mov", "mp4", "mpe", "mpeg", "mpg", "mts", "mxf", "ogm", "ogv", "rm",
                "rmvb", "ts", "vob", "webm", "wmv",
            ],
            Filter::Everything | Filter::Folder => &[],
        }
    }

    fn matches(self, entry: &Entry) -> bool {
        match self {
            Filter::Everything => true,
            Filter::Folder => entry.is_folder(),
            Filter::Executable if entry.is_program() => true,
            _ => !entry.is_folder() && has_extension(entry, self.extensions()),
        }
    }
}

fn extension<'a>(entry: &Entry<'a>) -> &'a [u8] {
    let name = entry.lower_name();
    match memchr::memrchr(b'.', name) {
        Some(dot) if dot > 0 => &name[dot + 1..],
        _ => b"",
    }
}

fn has_extension<T: AsRef<str>>(entry: &Entry, list: &[T]) -> bool {
    let extension = extension(entry);
    !extension.is_empty()
        && list
            .iter()
            .any(|known| known.as_ref().as_bytes() == extension)
}

enum Place {
    Anywhere,
    Start,
    End,
}

enum Term {
    All(Vec<Term>),
    Any(Vec<Term>),
    Not(Box<Term>),
    Text {
        finder: Box<Finder<'static>>,
        text: Vec<u8>,
        case: bool,
        word: bool,
        in_path: bool,
        place: Place,
    },
    Pattern {
        regex: Regex,
        in_path: bool,
    },
    Extensions(Vec<String>),
    Kind(Filter),
    IsFolder(bool),
    Size(std::ops::RangeInclusive<u64>),
    /* From the first second up to, but not including, the last. */
    Modified(std::ops::Range<i64>),
    Empty,
}

pub struct Query {
    filter: Filter,
    root: Term,
}

type Parsed<T> = Result<T, String>;

impl Query {
    pub fn new(text: &str, options: Options, filter: Filter) -> Parsed<Self> {
        let root = if options.regex {
            if text.is_empty() {
                Term::All(Vec::new())
            } else {
                Term::Pattern {
                    regex: compile(text, options.match_case)?,
                    in_path: options.match_path,
                }
            }
        } else {
            let tokens = tokens(text);
            let mut parser = Parser {
                tokens: &tokens,
                at: 0,
                depth: 0,
                options,
            };
            parser.list(false)?
        };
        Ok(Self { filter, root })
    }

    pub fn matches(&self, index: &Index, entry: &Entry, paths: &mut PathMemory) -> bool {
        self.filter.matches(entry) && self.root.matches(index, entry, paths)
    }
}

fn compile(pattern: &str, case: bool) -> Parsed<Regex> {
    RegexBuilder::new(pattern)
        .case_insensitive(!case)
        .size_limit(1 << 22)
        .build()
        .map_err(|_| "This regular expression is not complete or not valid.".to_string())
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    /* `quoted`: its * and ? are plain characters. */
    Word { text: String, quoted: bool },
    Or,
    Not,
    Open,
    Close,
}

fn tokens(text: &str) -> Vec<Token> {
    let mut list = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(&ch) = chars.peek() {
        match ch {
            ' ' | '\t' => {
                chars.next();
            }
            '|' => {
                chars.next();
                list.push(Token::Or);
            }
            '!' => {
                chars.next();
                list.push(Token::Not);
            }
            '<' => {
                chars.next();
                list.push(Token::Open);
            }
            '>' => {
                chars.next();
                list.push(Token::Close);
            }
            _ => {
                let mut word = String::new();
                let mut quoted = false;
                let mut inside = false;
                while let Some(&ch) = chars.peek() {
                    /* size:>1mb and dm:<2024 compare; they do not group. */
                    let compares = matches!(ch, '<' | '>') && word.ends_with(':');
                    if !inside && !compares && matches!(ch, ' ' | '\t' | '|' | '<' | '>') {
                        break;
                    }
                    chars.next();
                    if ch == '"' {
                        inside = !inside;
                        quoted = true;
                    } else {
                        word.push(ch);
                    }
                }
                list.push(Token::Word { text: word, quoted });
            }
        }
    }
    list
}

struct Parser<'a> {
    tokens: &'a [Token],
    at: usize,
    /* Of groups in groups; what goes deeper than anyone types would run out of stack. */
    depth: usize,
    options: Options,
}

impl Parser<'_> {
    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.at).cloned();
        self.at += 1;
        token
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    /* Words side by side must all match; | binds tighter, as in Everything. */
    fn list(&mut self, in_group: bool) -> Parsed<Term> {
        let mut all = Vec::new();
        while let Some(token) = self.peek() {
            match token {
                Token::Close => {
                    self.at += 1;
                    if in_group {
                        break;
                    }
                    continue;
                }
                Token::Or => {
                    self.at += 1;
                    continue;
                }
                _ => {}
            }
            let mut any = vec![self.one()?];
            while self.peek() == Some(&Token::Or) {
                self.at += 1;
                if matches!(
                    self.peek(),
                    Some(Token::Word { .. } | Token::Not | Token::Open)
                ) {
                    any.push(self.one()?);
                }
            }
            all.push(if any.len() == 1 {
                any.remove(0)
            } else {
                Term::Any(any)
            });
        }
        Ok(Term::All(all))
    }

    fn one(&mut self) -> Parsed<Term> {
        const DEEPEST: usize = 100;
        if self.depth >= DEEPEST {
            return Err("There are too many groups in this search.".to_string());
        }
        self.depth += 1;
        let term = self.term();
        self.depth -= 1;
        term
    }

    fn term(&mut self) -> Parsed<Term> {
        match self.next() {
            /* A ! still waiting for its word excludes nothing. */
            Some(Token::Not) => match self.peek() {
                Some(Token::Word { .. } | Token::Open | Token::Not) => {
                    Ok(Term::Not(Box::new(self.one()?)))
                }
                _ => Ok(Term::All(Vec::new())),
            },
            Some(Token::Open) => self.list(true),
            Some(Token::Word { text, quoted }) => word(&text, quoted, self.options),
            _ => Ok(Term::All(Vec::new())),
        }
    }
}

fn word(text: &str, quoted: bool, options: Options) -> Parsed<Term> {
    /* Functions apply to the rest of the word, but nobody means a hundred of them. */
    const MOST_FUNCTIONS: usize = 100;
    if let Some((name, rest)) = text.split_once(':')
        && rest.bytes().filter(|byte| *byte == b':').count() < MOST_FUNCTIONS
        && let Some(term) = function(&name.to_ascii_lowercase(), rest, quoted, options)?
    {
        return Ok(term);
    }
    plain(text, quoted, options, Place::Anywhere)
}

/* None: not a function, so the colon is part of the name looked for. */
fn function(name: &str, rest: &str, quoted: bool, options: Options) -> Parsed<Option<Term>> {
    let and_rest = |term: Term, options: Options| -> Parsed<Option<Term>> {
        if rest.is_empty() {
            return Ok(Some(term));
        }
        Ok(Some(Term::All(vec![term, word(rest, quoted, options)?])))
    };
    let everything = || Term::All(Vec::new());
    let kind = |filter: Filter| and_rest(Term::Kind(filter), options);
    match name {
        "ext" => {
            let list: Vec<String> = rest
                .split([';', ','])
                .map(|part| part.trim().trim_start_matches('.').to_ascii_lowercase())
                .filter(|part| !part.is_empty())
                .collect();
            Ok(Some(if list.is_empty() {
                everything()
            } else {
                Term::Extensions(list)
            }))
        }
        "size" => Ok(Some(if rest.is_empty() {
            everything()
        } else {
            Term::Size(size_range(rest).ok_or("size: takes a size such as >10mb or 1mb..5mb.")?)
        })),
        "dm" | "datemodified" => {
            Ok(Some(if rest.is_empty() {
                everything()
            } else {
                Term::Modified(date_range(rest).ok_or(
                    "dm: takes a date such as today, thisweek, 2024, 2024-05 or >2024-05-31.",
                )?)
            }))
        }
        "folder" | "folders" => and_rest(Term::IsFolder(true), options),
        "file" | "files" => and_rest(Term::IsFolder(false), options),
        "audio" => kind(Filter::Audio),
        "zip" => kind(Filter::Compressed),
        "doc" => kind(Filter::Document),
        "exe" => kind(Filter::Executable),
        "pic" => kind(Filter::Picture),
        "video" => kind(Filter::Video),
        "path" => and_rest(
            everything(),
            Options {
                match_path: true,
                ..options
            },
        ),
        "case" => and_rest(
            everything(),
            Options {
                match_case: true,
                ..options
            },
        ),
        "ww" | "wholeword" => and_rest(
            everything(),
            Options {
                whole_word: true,
                ..options
            },
        ),
        "startwith" => Ok(Some(plain(rest, true, options, Place::Start)?)),
        "endwith" => Ok(Some(plain(rest, true, options, Place::End)?)),
        "empty" => Ok(Some(Term::Empty)),
        "regex" => Ok(Some(if rest.is_empty() {
            everything()
        } else {
            Term::Pattern {
                regex: compile(rest, options.match_case)?,
                in_path: options.match_path,
            }
        })),
        _ => Ok(None),
    }
}

fn plain(text: &str, quoted: bool, options: Options, place: Place) -> Parsed<Term> {
    if text.is_empty() {
        return Ok(Term::All(Vec::new()));
    }
    let home = dirs::home_dir().map(|home| home.to_string_lossy().into_owned());
    let text = match (text.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => format!("{home}/{rest}"),
        _ => text.to_string(),
    };
    /* A word with a slash can only be meant for the path. */
    let in_path = options.match_path || text.contains('/');
    if !quoted && text.contains(['*', '?']) {
        let mut pattern = String::from("(?s)^");
        for ch in text.chars() {
            match ch {
                '*' => pattern.push_str(".*"),
                '?' => pattern.push('.'),
                ch => pattern.push_str(&regex::escape(ch.encode_utf8(&mut [0; 4]))),
            }
        }
        pattern.push('$');
        return Ok(Term::Pattern {
            regex: compile(&pattern, options.match_case)?,
            in_path,
        });
    }
    let text = if options.match_case {
        text
    } else {
        text.to_lowercase()
    }
    .into_bytes();
    Ok(Term::Text {
        finder: Box::new(Finder::new(&text).into_owned()),
        text,
        case: options.match_case,
        word: options.whole_word,
        in_path,
        place,
    })
}

impl Term {
    fn matches(&self, index: &Index, entry: &Entry, paths: &mut PathMemory) -> bool {
        match self {
            Term::All(terms) => terms.iter().all(|term| term.matches(index, entry, paths)),
            Term::Any(terms) => terms.iter().any(|term| term.matches(index, entry, paths)),
            Term::Not(term) => !term.matches(index, entry, paths),
            Term::Text {
                finder,
                text,
                case,
                word,
                in_path,
                place,
            } => {
                let folded;
                let hay: &[u8] = if *in_path {
                    let path = paths.path_of(index, entry);
                    if *case {
                        path
                    } else {
                        folded = fold(path);
                        &folded
                    }
                } else if *case {
                    entry.name()
                } else if entry.lower_name().is_ascii() || text.is_ascii() {
                    entry.lower_name()
                } else {
                    folded = fold(entry.name());
                    &folded
                };
                match place {
                    Place::Start => hay.starts_with(text),
                    Place::End => hay.ends_with(text),
                    Place::Anywhere if *word => finder
                        .find_iter(hay)
                        .any(|at| stands_alone(hay, at, at + text.len())),
                    Place::Anywhere => finder.find(hay).is_some(),
                }
            }
            Term::Pattern { regex, in_path } => regex.is_match(if *in_path {
                paths.path_of(index, entry)
            } else {
                entry.name()
            }),
            Term::Extensions(list) => !entry.is_folder() && has_extension(entry, list),
            Term::Kind(filter) => filter.matches(entry),
            Term::IsFolder(wanted) => entry.is_folder() == *wanted,
            Term::Size(range) => entry.size().is_some_and(|size| range.contains(&size)),
            Term::Modified(range) => entry.modified().is_some_and(|time| range.contains(&time)),
            Term::Empty => {
                entry.size() == Some(0)
                    || (entry.is_folder() && index.children_of(entry.id).is_empty())
            }
        }
    }
}

fn fold(bytes: &[u8]) -> Vec<u8> {
    if bytes.is_ascii() {
        return bytes.to_ascii_lowercase();
    }
    String::from_utf8_lossy(bytes).to_lowercase().into_bytes()
}

fn stands_alone(hay: &[u8], start: usize, end: usize) -> bool {
    let part_of_word = |byte: &u8| byte.is_ascii_alphanumeric() || *byte >= 0x80;
    !start
        .checked_sub(1)
        .and_then(|at| hay.get(at))
        .is_some_and(part_of_word)
        && !hay.get(end).is_some_and(part_of_word)
}

fn parse_size(text: &str) -> Option<u64> {
    let text = text.trim().to_ascii_lowercase();
    let digits = text
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(text.len());
    let number: f64 = text[..digits].parse().ok()?;
    let unit: u64 = match text[digits..].trim() {
        "" | "b" => 1,
        "k" | "kb" => 1 << 10,
        "m" | "mb" => 1 << 20,
        "g" | "gb" => 1 << 30,
        "t" | "tb" => 1 << 40,
        _ => return None,
    };
    Some((number * unit as f64) as u64)
}

fn size_range(text: &str) -> Option<std::ops::RangeInclusive<u64>> {
    const KB: u64 = 1 << 10;
    const MB: u64 = 1 << 20;
    match text.to_ascii_lowercase().as_str() {
        "empty" => return Some(0..=0),
        "tiny" => return Some(1..=10 * KB),
        "small" => return Some(10 * KB + 1..=100 * KB),
        "medium" => return Some(100 * KB + 1..=MB),
        "large" => return Some(MB + 1..=16 * MB),
        "huge" => return Some(16 * MB + 1..=128 * MB),
        "gigantic" => return Some(128 * MB + 1..=u64::MAX),
        _ => {}
    }
    if let Some((from, to)) = text.split_once("..") {
        return Some(parse_size(from)?..=parse_size(to)?);
    }
    if let Some(rest) = text.strip_prefix(">=") {
        return Some(parse_size(rest)?..=u64::MAX);
    }
    if let Some(rest) = text.strip_prefix("<=") {
        return Some(0..=parse_size(rest)?);
    }
    if let Some(rest) = text.strip_prefix('>') {
        return Some(parse_size(rest)?.saturating_add(1)..=u64::MAX);
    }
    if let Some(rest) = text.strip_prefix('<') {
        return Some(0..=parse_size(rest)?.checked_sub(1)?);
    }
    let size = parse_size(text)?;
    Some(size..=size)
}

/* The days a written date stands for: a day, a month, a year or a word such as today. */
fn days(text: &str) -> Option<(NaiveDate, NaiveDate)> {
    let today = Local::now().date_naive();
    let day = Duration::days(1);
    let month = |year: i32, month: u32| {
        let first = NaiveDate::from_ymd_opt(year, month, 1)?;
        let next = if month == 12 {
            NaiveDate::from_ymd_opt(year + 1, 1, 1)?
        } else {
            NaiveDate::from_ymd_opt(year, month + 1, 1)?
        };
        Some((first, next))
    };
    let year = |year: i32| {
        Some((
            NaiveDate::from_ymd_opt(year, 1, 1)?,
            NaiveDate::from_ymd_opt(year + 1, 1, 1)?,
        ))
    };
    let monday = today - Duration::days(today.weekday().num_days_from_monday().into());
    match text.to_ascii_lowercase().as_str() {
        "today" => return Some((today, today + day)),
        "yesterday" => return Some((today - day, today)),
        "thisweek" => return Some((monday, monday + Duration::days(7))),
        "lastweek" => return Some((monday - Duration::days(7), monday)),
        "thismonth" => return month(today.year(), today.month()),
        "lastmonth" => {
            let before = today.with_day(1)? - day;
            return month(before.year(), before.month());
        }
        "thisyear" => return year(today.year()),
        "lastyear" => return year(today.year() - 1),
        _ => {}
    }
    let parts: Vec<&str> = text.split(['-', '/', '.']).collect();
    match parts.as_slice() {
        [y] if y.len() == 4 => year(y.parse().ok()?),
        [y, m] => month(y.parse().ok()?, m.parse().ok()?),
        [y, m, d] => {
            let date = NaiveDate::from_ymd_opt(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?)?;
            Some((date, date + day))
        }
        _ => None,
    }
}

fn date_range(text: &str) -> Option<std::ops::Range<i64>> {
    let start = |date: NaiveDate| {
        let midnight = date.and_hms_opt(0, 0, 0)?;
        Local
            .from_local_datetime(&midnight)
            .earliest()
            .map(|time| time.timestamp())
    };
    let both = |text: &str| {
        let (from, to) = days(text)?;
        Some((start(from)?, start(to)?))
    };
    if let Some((from, to)) = text.split_once("..") {
        return Some(both(from)?.0..both(to)?.1);
    }
    if let Some(rest) = text.strip_prefix(">=") {
        return Some(both(rest)?.0..i64::MAX);
    }
    if let Some(rest) = text.strip_prefix("<=") {
        return Some(i64::MIN..both(rest)?.1);
    }
    if let Some(rest) = text.strip_prefix('>') {
        return Some(both(rest)?.1..i64::MAX);
    }
    if let Some(rest) = text.strip_prefix('<') {
        return Some(i64::MIN..both(rest)?.0);
    }
    let (from, to) = both(text)?;
    Some(from..to)
}
