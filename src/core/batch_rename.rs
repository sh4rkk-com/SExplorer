/* Renaming several items at once. A recipe turns every old name into a new one, which the
window shows before anything happens. The renames are then laid out as steps in which no
step can meet a name that is still in use, so that "1, 2, 3" may become "2, 3, 4" and two
files may swap names. Either all steps happen or none: a step that fails takes back the
ones before it. Undo runs the same steps the other way round. */

use std::borrow::Cow;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use crate::core::utils::files::rename_path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: PathBuf,
    pub is_dir: bool,
    /* Year, month and day of the last change, as {date} writes it. */
    pub date: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LetterCase {
    #[default]
    Keep,
    Lower,
    Upper,
    Title,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    /* The new name. {name} is the old one, {n} a number ({nnn} has three digits). */
    pub pattern: String,
    pub start: u64,
    pub find: String,
    pub replace: String,
    pub regex: bool,
    pub match_case: bool,
    pub case: LetterCase,
    pub with_extension: bool,
}

impl Default for Recipe {
    fn default() -> Self {
        Self {
            pattern: "{name}".to_string(),
            start: 1,
            find: String::new(),
            replace: String::new(),
            regex: false,
            match_case: false,
            case: LetterCase::Keep,
            with_extension: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    NotAllowed,
    /* Two of the new names are the same. */
    Twice,
    /* An item that is not being renamed has this name. */
    Taken,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub from: PathBuf,
    pub to: PathBuf,
    pub problem: Option<Problem>,
}

impl Change {
    pub fn is_new(&self) -> bool {
        self.from != self.to
    }
}

pub type Step = (PathBuf, PathBuf);

/* Drives that ignore case see "A" and "a" as one name. */
fn key(path: &Path) -> Cow<'_, Path> {
    if cfg!(windows) {
        Cow::Owned(PathBuf::from(path.to_string_lossy().to_lowercase()))
    } else {
        Cow::Borrowed(path)
    }
}

fn split_name(item: &Item, with_extension: bool) -> (String, String) {
    let whole = item
        .path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    if item.is_dir || with_extension {
        return (whole, String::new());
    }
    let name = Path::new(&whole);
    match (name.file_stem(), name.extension()) {
        (Some(stem), Some(extension)) => (
            stem.to_string_lossy().into_owned(),
            format!(".{}", extension.to_string_lossy()),
        ),
        _ => (whole, String::new()),
    }
}

/* What to look for, or why it cannot be understood. */
pub fn finder(recipe: &Recipe) -> Result<Option<regex::Regex>, String> {
    if recipe.find.is_empty() {
        return Ok(None);
    }
    let text = if recipe.regex {
        recipe.find.clone()
    } else {
        regex::escape(&recipe.find)
    };
    regex::RegexBuilder::new(&text)
        .case_insensitive(!recipe.match_case)
        .build()
        .map(Some)
        .map_err(|err| err.to_string())
}

fn title_case(text: &str) -> String {
    let mut start = true;
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        if start {
            out.extend(letter.to_uppercase());
        } else {
            out.extend(letter.to_lowercase());
        }
        start = !letter.is_alphanumeric() && letter != '\'' && letter != '’';
    }
    out
}

/* The digits of a number tag at the start of `text`: 3 for "{nnn}". */
fn number_tag(text: &str) -> Option<usize> {
    let digits = text.strip_prefix('{')?.find('}')?;
    (digits > 0 && text[1..=digits].chars().all(|letter| letter == 'n')).then_some(digits)
}

fn fill(pattern: &str, name: &str, date: &str, number: u64) -> String {
    let mut out = String::with_capacity(pattern.len() + name.len());
    let mut rest = pattern;
    while let Some(letter) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("{name}") {
            out.push_str(name);
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{date}") {
            out.push_str(date);
            rest = after;
        } else if let Some(digits) = number_tag(rest) {
            out.push_str(&format!("{number:0digits$}"));
            rest = &rest[digits + 2..];
        } else {
            out.push(letter);
            rest = &rest[letter.len_utf8()..];
        }
    }
    out
}

/* One plain name for many items gets numbers, as Explorer gives them: "Trip (1)". */
fn numbered(pattern: &str) -> Cow<'_, str> {
    let tells_apart = pattern.contains("{name}")
        || pattern
            .char_indices()
            .any(|(at, _)| number_tag(&pattern[at..]).is_some());
    if tells_apart || pattern.trim().is_empty() {
        Cow::Borrowed(pattern)
    } else {
        Cow::Owned(format!("{} ({{n}})", pattern.trim_end()))
    }
}

pub fn plan(
    items: &[Item],
    recipe: &Recipe,
    allowed: impl Fn(&str) -> bool,
    taken: impl Fn(&Path, &Path) -> bool,
) -> Result<Vec<Change>, String> {
    let find = finder(recipe)?;
    let pattern = if items.len() > 1 {
        numbered(&recipe.pattern)
    } else {
        Cow::Borrowed(recipe.pattern.as_str())
    };
    let mut changes: Vec<Change> = items
        .iter()
        .zip(recipe.start..)
        .map(|(item, number)| {
            let (mut name, extension) = split_name(item, recipe.with_extension);
            if let Some(find) = &find {
                name = if recipe.regex {
                    find.replace_all(&name, recipe.replace.as_str())
                } else {
                    find.replace_all(&name, regex::NoExpand(&recipe.replace))
                }
                .into_owned();
            }
            let mut name = fill(&pattern, &name, &item.date, number);
            name = match recipe.case {
                LetterCase::Keep => name,
                LetterCase::Lower => name.to_lowercase(),
                LetterCase::Upper => name.to_uppercase(),
                LetterCase::Title => title_case(&name),
            };
            let old = item.path.file_name().unwrap_or_default().to_string_lossy();
            let full = format!("{name}{extension}");
            /* An item that keeps its name is left alone, even one with an odd name. */
            if full == old {
                return Change {
                    from: item.path.clone(),
                    to: item.path.clone(),
                    problem: None,
                };
            }
            let full = format!("{}{extension}", name.trim());
            let fine = !name.trim().is_empty() && full.len() <= 255 && allowed(&full);
            Change {
                from: item.path.clone(),
                to: item.path.with_file_name(if fine { &full } else { &name }),
                problem: (!fine).then_some(Problem::NotAllowed),
            }
        })
        .collect();

    let mut wanted: HashMap<PathBuf, usize> = HashMap::new();
    for change in &changes {
        *wanted.entry(key(&change.to).into_owned()).or_default() += 1;
    }
    let moving: std::collections::HashSet<PathBuf> = changes
        .iter()
        .map(|change| key(&change.from).into_owned())
        .collect();
    for change in changes
        .iter_mut()
        .filter(|change| change.problem.is_none() && change.is_new())
    {
        let to = key(&change.to);
        if wanted.get(to.as_ref()).is_some_and(|count| *count > 1) {
            change.problem = Some(Problem::Twice);
        } else if !moving.contains(to.as_ref()) && taken(&change.from, &change.to) {
            change.problem = Some(Problem::Taken);
        }
    }
    Ok(changes)
}

/* Items inside a folder that is renamed as well come before the folder, and an item whose
new name is still in use waits for the one that has it. A ring of names is opened by moving
one of them aside. */
pub fn steps_for(changes: &[Change]) -> Vec<Step> {
    let mut todo: Vec<&Change> = changes.iter().filter(|c| c.is_new()).collect();
    todo.sort_by_key(|change| std::cmp::Reverse(change.from.components().count()));
    let place: HashMap<PathBuf, usize> = todo
        .iter()
        .enumerate()
        .map(|(at, change)| (key(&change.from).into_owned(), at))
        .collect();
    let mut done = vec![false; todo.len()];
    let mut steps = Vec::with_capacity(todo.len());
    for first in 0..todo.len() {
        if done[first] {
            continue;
        }
        let mut chain = vec![first];
        let mut aside = None;
        done[first] = true;
        while let Some(&next) = chain
            .last()
            .and_then(|last| place.get(key(&todo[*last].to).as_ref()))
        {
            if next == first && chain.len() > 1 {
                let name = format!(".rename-{}-{first}~", std::process::id());
                let parked = todo[first].from.with_file_name(name);
                steps.push((todo[first].from.clone(), parked.clone()));
                aside = Some(parked);
            }
            if done[next] {
                break;
            }
            done[next] = true;
            chain.push(next);
        }
        while let Some(at) = chain.pop() {
            let from = match aside.take() {
                Some(parked) if at == first => parked,
                other => {
                    aside = other;
                    todo[at].from.clone()
                }
            };
            steps.push((from, todo[at].to.clone()));
        }
    }
    steps
}

pub fn backwards(steps: &[Step]) -> Vec<Step> {
    steps
        .iter()
        .rev()
        .map(|(from, to)| (to.clone(), from.clone()))
        .collect()
}

pub fn perform(steps: &[Step]) -> io::Result<()> {
    for (at, (from, to)) in steps.iter().enumerate() {
        if let Err(err) = rename_path(from, to) {
            for (from, to) in backwards(&steps[..at]) {
                if let Err(second) = rename_path(&from, &to) {
                    return Err(io::Error::other(format!(
                        "{err} ({} is now called {}: {second})",
                        to.display(),
                        from.display()
                    )));
                }
            }
            return Err(io::Error::new(
                err.kind(),
                format!("{}: {err}", from.display()),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/batch_rename.rs"]
mod tests;
