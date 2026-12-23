/* All names in one block of bytes, and a few numbers per file beside it. Millions of files
fit in some hundred megabytes, and going through all of them takes a few milliseconds. */

use std::collections::HashMap;
use std::io::{Error, Read, Result, Write};
use std::path::{Path, PathBuf};

pub const NONE: u32 = u32::MAX;
const NO_TIME: i64 = i64::MIN;
const MAGIC: &[u8; 8] = b"SXINDEX1";

pub mod flag {
    pub const FOLDER: u8 = 1;
    pub const LINK: u8 = 2;
    pub const PROGRAM: u8 = 4;
    pub const GONE: u8 = 8;
    /* A folder that was read in the very moment it changed: its time says nothing about
    what came right after. */
    pub const UNSETTLED: u8 = 16;
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Record {
    pub name_at: u32,
    pub name_len: u16,
    pub flags: u8,
    pub parent: u32,
    pub size: u64,
    pub modified: i64,
}

/* What a scan finds out about one file. */
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: Vec<u8>,
    pub flags: u8,
    pub size: u64,
    pub modified: Option<i64>,
}

#[derive(Default)]
pub struct Index {
    names: Vec<u8>,
    /* The same bytes with A-Z in lower case, for searches that ignore case. */
    lower: Vec<u8>,
    records: Vec<Record>,
    /* Per folder, where its files start in `children`; filled by `arrange`. */
    first_child: Vec<u32>,
    children: Vec<u32>,
    /* What was added to folders since then. */
    added: HashMap<u32, Vec<u32>>,
    roots: Vec<u32>,
    gone: usize,
    /* The roots' children were read completely at least once. */
    pub complete: bool,
}

#[derive(Clone, Copy)]
pub struct Entry<'a> {
    index: &'a Index,
    pub id: u32,
}

impl<'a> Entry<'a> {
    fn record(&self) -> &'a Record {
        &self.index.records[self.id as usize]
    }

    fn bytes(&self, block: &'a [u8]) -> &'a [u8] {
        let record = self.record();
        let at = record.name_at as usize;
        &block[at..at + record.name_len as usize]
    }

    pub fn name(&self) -> &'a [u8] {
        self.bytes(&self.index.names)
    }

    pub fn lower_name(&self) -> &'a [u8] {
        self.bytes(&self.index.lower)
    }

    pub fn parent(&self) -> u32 {
        self.record().parent
    }

    pub fn is_root(&self) -> bool {
        self.parent() == NONE
    }

    pub fn is_folder(&self) -> bool {
        self.record().flags & flag::FOLDER != 0
    }

    pub fn is_program(&self) -> bool {
        self.record().flags & flag::PROGRAM != 0
    }

    pub fn is_gone(&self) -> bool {
        self.record().flags & flag::GONE != 0
    }

    pub fn size(&self) -> Option<u64> {
        (!self.is_folder()).then_some(self.record().size)
    }

    pub fn is_unsettled(&self) -> bool {
        self.record().flags & flag::UNSETTLED != 0
    }

    pub fn modified(&self) -> Option<i64> {
        Some(self.record().modified).filter(|time| *time != NO_TIME)
    }
}

/* Files of one folder follow each other, so its path is worth keeping for the next one. */
pub struct PathMemory {
    folder: u32,
    path: Vec<u8>,
}

impl Default for PathMemory {
    fn default() -> Self {
        Self {
            folder: NONE,
            path: Vec::new(),
        }
    }
}

impl PathMemory {
    /* The whole path of an entry, valid until the next call. */
    pub fn path_of(&mut self, index: &Index, entry: &Entry) -> &[u8] {
        if entry.is_root() {
            self.folder = NONE;
            self.path = entry.name().to_vec();
            return &self.path;
        }
        let folder = entry.parent();
        let mut end = self.path.len();
        if self.folder != folder {
            self.path = index.path_bytes(folder);
            if self.path.last() != Some(&b'/') {
                self.path.push(b'/');
            }
            self.folder = folder;
            end = self.path.len();
        } else if let Some(slash) = memchr::memrchr(b'/', &self.path) {
            end = slash + 1;
        }
        self.path.truncate(end);
        self.path.extend_from_slice(entry.name());
        &self.path
    }
}

impl Index {
    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn living(&self) -> usize {
        self.records.len() - self.gone
    }

    pub fn entry(&self, id: u32) -> Entry<'_> {
        Entry { index: self, id }
    }

    pub fn push(&mut self, parent: u32, found: &Found) -> Option<u32> {
        let id = u32::try_from(self.records.len()).ok()?;
        let name_at = u32::try_from(self.names.len()).ok()?;
        let name_len = u16::try_from(found.name.len()).ok()?;
        self.names.extend_from_slice(&found.name);
        self.lower
            .extend(found.name.iter().map(u8::to_ascii_lowercase));
        self.records.push(Record {
            name_at,
            name_len,
            flags: found.flags,
            parent,
            size: found.size,
            modified: found.modified.unwrap_or(NO_TIME),
        });
        if parent == NONE {
            self.roots.push(id);
        }
        Some(id)
    }

    /* Adds to a folder whose children are arranged already. */
    pub fn add(&mut self, parent: u32, found: &Found) -> Option<u32> {
        let id = self.push(parent, found)?;
        self.added.entry(parent).or_default().push(id);
        Some(id)
    }

    /* The values a file has now. Returns whether they are others than before. */
    pub fn update(&mut self, id: u32, found: &Found) -> bool {
        let record = &mut self.records[id as usize];
        let now = Record {
            size: found.size,
            modified: found.modified.unwrap_or(NO_TIME),
            flags: found.flags,
            ..*record
        };
        std::mem::replace(record, now) != now
    }

    /* A folder's time tells whether it changed since it was read. */
    pub fn set_read_at(&mut self, id: u32, found: &Found) {
        let record = &mut self.records[id as usize];
        record.modified = found.modified.unwrap_or(NO_TIME);
        record.flags = (record.flags & !flag::UNSETTLED) | (found.flags & flag::UNSETTLED);
    }

    /* Takes an entry out, with everything below it. */
    pub fn remove(&mut self, id: u32) {
        let mut below = vec![id];
        while let Some(id) = below.pop() {
            if self.entry(id).is_gone() {
                continue;
            }
            if self.entry(id).is_folder() {
                below.extend(self.children_of(id));
            }
            self.records[id as usize].flags |= flag::GONE;
            self.gone += 1;
        }
    }

    /* Puts every folder's children together. */
    pub fn arrange(&mut self) {
        let mut first = vec![0u32; self.records.len() + 1];
        for record in &self.records {
            if record.parent != NONE {
                first[record.parent as usize + 1] += 1;
            }
        }
        for at in 1..first.len() {
            first[at] += first[at - 1];
        }
        let mut next = first.clone();
        let mut children = vec![0u32; *first.last().unwrap_or(&0) as usize];
        for (id, record) in self.records.iter().enumerate() {
            if record.parent != NONE {
                let slot = &mut next[record.parent as usize];
                children[*slot as usize] = id as u32;
                *slot += 1;
            }
        }
        (self.first_child, self.children) = (first, children);
        self.added.clear();
        self.names.shrink_to_fit();
        self.lower.shrink_to_fit();
        self.records.shrink_to_fit();
        let ids = 0..self.records.len() as u32;
        self.roots = ids.filter(|id| self.entry(*id).is_root()).collect();
    }

    pub fn children_of(&self, id: u32) -> Vec<u32> {
        let at = id as usize;
        let arranged = match (self.first_child.get(at), self.first_child.get(at + 1)) {
            (Some(start), Some(end)) => &self.children[*start as usize..*end as usize],
            _ => &[],
        };
        arranged
            .iter()
            .chain(self.added.get(&id).into_iter().flatten())
            .copied()
            .filter(|child| !self.entry(*child).is_gone())
            .collect()
    }

    pub fn roots(&self) -> Vec<u32> {
        self.roots
            .iter()
            .copied()
            .filter(|id| !self.entry(*id).is_gone())
            .collect()
    }

    pub fn path_bytes(&self, id: u32) -> Vec<u8> {
        let mut parts = Vec::with_capacity(12);
        let mut at = id;
        while at != NONE {
            let entry = self.entry(at);
            parts.push(entry.name());
            at = entry.parent();
        }
        let mut path = Vec::with_capacity(parts.iter().map(|part| part.len() + 1).sum());
        for part in parts.iter().rev() {
            if !path.is_empty() && path.last() != Some(&b'/') {
                path.push(b'/');
            }
            path.extend_from_slice(part);
        }
        path
    }

    pub fn path(&self, id: u32) -> PathBuf {
        use std::os::unix::ffi::OsStringExt;
        PathBuf::from(std::ffi::OsString::from_vec(self.path_bytes(id)))
    }

    /* The entry of a path; the root that lies deepest is the one it belongs to. */
    pub fn find_path(&self, path: &Path) -> Option<u32> {
        use std::os::unix::ffi::OsStrExt;
        let mut root: Option<(PathBuf, u32)> = None;
        for id in self.roots() {
            let place = self.path(id);
            if path.starts_with(&place)
                && root
                    .as_ref()
                    .is_none_or(|(best, _)| place.as_os_str().len() > best.as_os_str().len())
            {
                root = Some((place, id));
            }
        }
        let (place, mut at) = root?;
        for part in path.strip_prefix(&place).ok()?.components() {
            let name = part.as_os_str().as_bytes();
            at = self
                .children_of(at)
                .into_iter()
                .find(|child| self.entry(*child).name() == name)?;
        }
        Some(at)
    }

    /* What is gone still takes up room. Worth a new index once that is a good part of it. */
    pub fn is_wasteful(&self) -> bool {
        const LEAST: usize = 20_000;
        self.gone > LEAST.max(self.living() / 4)
    }

    /* Leaves out what is gone. */
    pub fn compacted(&self) -> Index {
        self.renumbered().0
    }

    /* The same with the new number of every entry, NONE for what is gone. A parent always
    comes before its children, so one pass is enough. */
    pub fn renumbered(&self) -> (Index, Vec<u32>) {
        let mut fresh = Index {
            complete: self.complete,
            ..Index::default()
        };
        let mut new_ids = vec![NONE; self.records.len()];
        for id in 0..self.records.len() {
            let entry = self.entry(id as u32);
            if entry.is_gone() {
                continue;
            }
            let record = self.records[id];
            let parent = match record.parent {
                NONE => NONE,
                parent => new_ids[parent as usize],
            };
            let name_at = fresh.names.len() as u32;
            fresh.names.extend_from_slice(entry.name());
            fresh.lower.extend_from_slice(entry.lower_name());
            new_ids[id] = fresh.records.len() as u32;
            fresh.records.push(Record {
                name_at,
                parent,
                ..record
            });
        }
        fresh.arrange();
        (fresh, new_ids)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let tidy;
        let index = if self.gone > 0 {
            tidy = self.compacted();
            &tidy
        } else {
            self
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
            remove_abandoned(dir);
        }
        let partial = path.with_extension(format!("{}.part", std::process::id()));
        let write = || -> Result<()> {
            use std::os::unix::fs::OpenOptionsExt;
            /* The names of all files are nobody else's business. */
            let file = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&partial)?;
            let mut out = std::io::BufWriter::with_capacity(1 << 20, file);
            out.write_all(MAGIC)?;
            out.write_all(&[index.complete.into()])?;
            out.write_all(&(index.records.len() as u64).to_le_bytes())?;
            out.write_all(&(index.names.len() as u64).to_le_bytes())?;
            for record in &index.records {
                out.write_all(&encode(record))?;
            }
            out.write_all(&index.names)?;
            out.flush()?;
            std::fs::rename(&partial, path)
        };
        write().inspect_err(|_| {
            let _ = std::fs::remove_file(&partial);
        })
    }

    pub fn load(path: &Path) -> Result<Index> {
        let mut bytes = Vec::new();
        std::fs::File::open(path)?.read_to_end(&mut bytes)?;
        Self::decode(&bytes).ok_or_else(|| Error::other("the index file is damaged"))
    }

    pub fn decode(bytes: &[u8]) -> Option<Index> {
        let rest = bytes.strip_prefix(MAGIC)?;
        let (complete, rest) = rest.split_first()?;
        let (count, rest) = rest.split_first_chunk::<8>()?;
        let (length, rest) = rest.split_first_chunk::<8>()?;
        let count = usize::try_from(u64::from_le_bytes(*count)).ok()?;
        let length = usize::try_from(u64::from_le_bytes(*length)).ok()?;
        let table = count.checked_mul(RECORD_SIZE)?;
        if rest.len() != table.checked_add(length)? || count >= NONE as usize {
            return None;
        }
        let (table, names) = rest.split_at(table);
        let mut records = Vec::with_capacity(count);
        for (id, chunk) in table.as_chunks::<RECORD_SIZE>().0.iter().enumerate() {
            let record = decode_record(chunk)?;
            let end = record.name_at as usize + record.name_len as usize;
            if end > length || (record.parent != NONE && record.parent as usize >= id) {
                return None;
            }
            records.push(record);
        }
        let mut index = Index {
            names: names.to_vec(),
            lower: names.to_ascii_lowercase(),
            records,
            complete: *complete != 0,
            ..Index::default()
        };
        index.arrange();
        Some(index)
    }
}

/* What a program that was ended while it saved has left behind. */
fn remove_abandoned(dir: &Path) {
    const LONG_AGO: std::time::Duration = std::time::Duration::from_secs(3600);
    for file in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = file.path();
        let age = file.metadata().and_then(|meta| meta.modified());
        if path.extension().is_some_and(|e| e == "part")
            && age.is_ok_and(|time| time.elapsed().is_ok_and(|age| age > LONG_AGO))
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

const RECORD_SIZE: usize = 27;

fn encode(record: &Record) -> [u8; RECORD_SIZE] {
    let mut bytes = [0; RECORD_SIZE];
    bytes[0..4].copy_from_slice(&record.name_at.to_le_bytes());
    bytes[4..6].copy_from_slice(&record.name_len.to_le_bytes());
    bytes[6] = record.flags;
    bytes[7..11].copy_from_slice(&record.parent.to_le_bytes());
    bytes[11..19].copy_from_slice(&record.size.to_le_bytes());
    bytes[19..27].copy_from_slice(&record.modified.to_le_bytes());
    bytes
}

fn decode_record(bytes: &[u8]) -> Option<Record> {
    Some(Record {
        name_at: u32::from_le_bytes(bytes[0..4].try_into().ok()?),
        name_len: u16::from_le_bytes(bytes[4..6].try_into().ok()?),
        flags: bytes[6],
        parent: u32::from_le_bytes(bytes[7..11].try_into().ok()?),
        size: u64::from_le_bytes(bytes[11..19].try_into().ok()?),
        modified: i64::from_le_bytes(bytes[19..27].try_into().ok()?),
    })
}
