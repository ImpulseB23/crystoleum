//! Moves an MP4's index in front of its media, so a player that's still downloading the file can
//! start on the first bytes it gets. Media Foundation writes the index last.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

const CONTAINERS: [[u8; 4]; 5] = [*b"moov", *b"trak", *b"mdia", *b"minf", *b"stbl"];

struct Atom<'a> {
    kind: [u8; 4],
    body: &'a [u8],
}

/// A top-level box: where it starts in the file and how long it is, header included.
struct Span {
    kind: [u8; 4],
    start: u64,
    len: u64,
}

struct Layout {
    spans: Vec<Span>,
    /// The index as it has to read once it sits in front of the media.
    moov: Vec<u8>,
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

fn atoms(mut data: &[u8]) -> io::Result<Vec<Atom<'_>>> {
    let mut out = Vec::new();
    while !data.is_empty() {
        let head = data.get(..8).ok_or_else(|| invalid("cut off box"))?;
        let (header, size) = match u32::from_be_bytes(head[..4].try_into().expect("four bytes")) {
            0 => (8, data.len()),
            1 => {
                let wide = data.get(8..16).ok_or_else(|| invalid("cut off box"))?;
                let size = u64::from_be_bytes(wide.try_into().expect("eight bytes"));
                (
                    16,
                    usize::try_from(size).map_err(|_| invalid("box too large"))?,
                )
            }
            n => (8, n as usize),
        };
        if size < header || size > data.len() {
            return Err(invalid("box size out of range"));
        }
        out.push(Atom {
            kind: head[4..8].try_into().expect("four bytes"),
            body: &data[header..size],
        });
        data = &data[size..];
    }
    Ok(out)
}

/// The chunk offsets of a `stco` (32-bit) or `co64` (64-bit) table.
fn offsets(table: &Atom) -> io::Result<Vec<u64>> {
    let width = if table.kind == *b"stco" { 4 } else { 8 };
    let count = table
        .body
        .get(4..8)
        .ok_or_else(|| invalid("cut off offset table"))?;
    let count = u32::from_be_bytes(count.try_into().expect("four bytes")) as usize;
    let entries = table
        .body
        .get(8..8 + count * width)
        .ok_or_else(|| invalid("cut off offset table"))?;
    Ok(entries
        .chunks_exact(width)
        .map(|e| match width {
            4 => u64::from(u32::from_be_bytes(e.try_into().expect("four bytes"))),
            _ => u64::from_be_bytes(e.try_into().expect("eight bytes")),
        })
        .collect())
}

fn is_table(kind: [u8; 4]) -> bool {
    kind == *b"stco" || kind == *b"co64"
}

/// The largest chunk offset under `atom`, and how many offsets sit in 32-bit tables.
fn survey(atom: &Atom, largest: &mut u64, narrow: &mut u64) -> io::Result<()> {
    if CONTAINERS.contains(&atom.kind) {
        for child in atoms(atom.body)? {
            survey(&child, largest, narrow)?;
        }
    } else if is_table(atom.kind) {
        let entries = offsets(atom)?;
        *largest = entries.iter().copied().fold(*largest, u64::max);
        if atom.kind == *b"stco" {
            *narrow += entries.len() as u64;
        }
    }
    Ok(())
}

/// Writes `atom` again with every chunk offset moved by `shift`. `wide` turns 32-bit offset
/// tables into 64-bit ones, for when the moved offsets no longer fit.
fn rebuild(atom: &Atom, shift: u64, wide: bool, out: &mut Vec<u8>) -> io::Result<()> {
    let start = out.len();
    let kind = if wide && atom.kind == *b"stco" {
        *b"co64"
    } else {
        atom.kind
    };
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&kind);
    if CONTAINERS.contains(&atom.kind) {
        for child in atoms(atom.body)? {
            rebuild(&child, shift, wide, out)?;
        }
    } else if is_table(atom.kind) {
        let entries = offsets(atom)?;
        out.extend_from_slice(&atom.body[..8]);
        for offset in entries {
            let moved = offset + shift;
            if kind == *b"stco" {
                let moved = u32::try_from(moved).map_err(|_| invalid("offset past 4 GB"))?;
                out.extend_from_slice(&moved.to_be_bytes());
            } else {
                out.extend_from_slice(&moved.to_be_bytes());
            }
        }
    } else {
        out.extend_from_slice(atom.body);
    }
    let size = u32::try_from(out.len() - start).map_err(|_| invalid("index past 4 GB"))?;
    out[start..start + 4].copy_from_slice(&size.to_be_bytes());
    Ok(())
}

/// The index of a file whose media starts `moov`'s new length later than it did.
fn moved_index(moov: &[u8]) -> io::Result<Vec<u8>> {
    let atom = Atom {
        kind: *b"moov",
        body: moov,
    };
    let (mut largest, mut narrow) = (0, 0);
    survey(&atom, &mut largest, &mut narrow)?;
    // The longest the new index can get: its old length plus four bytes per widened offset.
    let wide = largest + moov.len() as u64 + 16 + narrow * 4 > u64::from(u32::MAX);

    let mut sized = Vec::with_capacity(moov.len() + 8);
    rebuild(&atom, 0, wide, &mut sized)?;
    let mut out = Vec::with_capacity(sized.len());
    rebuild(&atom, sized.len() as u64, wide, &mut out)?;
    Ok(out)
}

/// The top-level boxes of `src`, `len` bytes long, or `None` if it isn't made of any.
fn spans<R: Read + Seek>(src: &mut R, len: u64) -> io::Result<Option<Vec<Span>>> {
    let mut spans = Vec::new();
    let mut at = 0;
    while at < len {
        let mut head = [0; 16];
        src.seek(SeekFrom::Start(at))?;
        let wanted = (len - at).min(16) as usize;
        src.read_exact(&mut head[..wanted])?;
        if wanted < 8 {
            return Ok(None);
        }
        let size = match u32::from_be_bytes(head[..4].try_into().expect("four bytes")) {
            0 => len - at,
            1 if wanted == 16 => u64::from_be_bytes(head[8..].try_into().expect("eight bytes")),
            1 => return Ok(None),
            n => u64::from(n),
        };
        if size < 8 || size > len - at {
            return Ok(None);
        }
        spans.push(Span {
            kind: head[4..8].try_into().expect("four bytes"),
            start: at,
            len: size,
        });
        at += size;
    }
    Ok(Some(spans))
}

/// What's inside the index at `span`, its header left out.
fn read_moov<R: Read + Seek>(src: &mut R, span: &Span) -> io::Result<Vec<u8>> {
    let mut moov = vec![0; usize::try_from(span.len).map_err(|_| invalid("index too large"))?];
    src.seek(SeekFrom::Start(span.start))?;
    src.read_exact(&mut moov)?;
    let header = if moov[..4] == [0, 0, 0, 1] { 16 } else { 8 };
    moov.drain(..header);
    Ok(moov)
}

/// Reads the top-level layout of `src`, `len` bytes long. `None` when the index is already in
/// front, or the file isn't a plain MP4 with one index after its media.
fn layout<R: Read + Seek>(src: &mut R, len: u64) -> io::Result<Option<Layout>> {
    let Some(spans) = spans(src, len)? else {
        return Ok(None);
    };
    let count = |kind: &[u8; 4]| spans.iter().filter(|s| s.kind == *kind).count();
    let media = spans.iter().position(|s| s.kind == *b"mdat");
    let index = spans.iter().position(|s| s.kind == *b"moov");
    let (Some(media), Some(index)) = (media, index) else {
        return Ok(None);
    };
    if count(b"moov") != 1 || count(b"moof") != 0 || index < media {
        return Ok(None);
    }

    let moov = moved_index(&read_moov(src, &spans[index])?)?;
    Ok(Some(Layout { spans, moov }))
}

fn write<R: Read + Seek, W: Write>(src: &mut R, layout: &Layout, out: &mut W) -> io::Result<()> {
    let mut placed = false;
    for span in &layout.spans {
        if span.kind == *b"moov" {
            continue;
        }
        if span.kind == *b"mdat" && !placed {
            out.write_all(&layout.moov)?;
            placed = true;
        }
        src.seek(SeekFrom::Start(span.start))?;
        let copied = io::copy(&mut src.by_ref().take(span.len), out)?;
        if copied != span.len {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
    }
    out.flush()
}

/// Writes `src` to `dst` with the index in front. Returns false, writing nothing, when `src`
/// already has it there or isn't a file this can rearrange.
pub(crate) fn copy(src: &Path, dst: &Path) -> io::Result<bool> {
    let mut file = File::open(src)?;
    let len = file.metadata()?.len();
    let Some(layout) = layout(&mut file, len)? else {
        return Ok(false);
    };
    let written = File::create(dst).and_then(|mut out| write(&mut file, &layout, &mut out));
    if written.is_err() {
        let _ = std::fs::remove_file(dst);
    }
    written.map(|()| true)
}

/// Moves the index of the file at `path` to the front, if it isn't there.
pub(crate) fn apply(path: &Path) -> io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let tmp = path.with_file_name(name);
    if copy(path, &tmp)? {
        std::fs::rename(&tmp, path).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })?;
    }
    Ok(())
}

/// Takes tracks out of the file at `path`, counted in the order they're listed in its index.
/// Only the index changes: what they held stays behind in the media, unused.
pub(crate) fn drop_tracks(path: &Path, unused: &[usize]) -> io::Result<()> {
    let mut file = File::options().read(true).write(true).open(path)?;
    let len = file.metadata()?.len();
    let span = spans(&mut file, len)?
        .and_then(|spans| spans.into_iter().find(|span| span.kind == *b"moov"))
        .ok_or_else(|| invalid("no index"))?;
    let moov = read_moov(&mut file, &span)?;
    let mut index = without_tracks(&moov, unused)?;
    let left = span.len - index.len() as u64;
    if span.start + span.len == len {
        file.seek(SeekFrom::Start(span.start))?;
        file.write_all(&index)?;
        file.set_len(span.start + index.len() as u64)?;
    } else {
        // Something follows it: the room it no longer needs is marked as free.
        let free = u32::try_from(left).map_err(|_| invalid("index too large"))?;
        index.extend_from_slice(&free.to_be_bytes());
        index.extend_from_slice(b"free");
        file.seek(SeekFrom::Start(span.start))?;
        file.write_all(&index)?;
    }
    file.sync_all()
}

/// The index `moov` (without its header) as a whole box, with some of its tracks left out.
fn without_tracks(moov: &[u8], unused: &[usize]) -> io::Result<Vec<u8>> {
    let mut out = vec![0; 4];
    out.extend_from_slice(b"moov");
    let mut track = 0;
    for atom in atoms(moov)? {
        if atom.kind == *b"trak" {
            track += 1;
            if unused.contains(&(track - 1)) {
                continue;
            }
        }
        rebuild(&atom, 0, false, &mut out)?;
    }
    let size = u32::try_from(out.len()).map_err(|_| invalid("index past 4 GB"))?;
    out[..4].copy_from_slice(&size.to_be_bytes());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }

    fn table(kind: &[u8; 4], offsets: &[u64]) -> Vec<u8> {
        let mut body = vec![0; 4];
        body.extend_from_slice(&(offsets.len() as u32).to_be_bytes());
        for o in offsets {
            match kind {
                b"stco" => body.extend_from_slice(&(*o as u32).to_be_bytes()),
                _ => body.extend_from_slice(&o.to_be_bytes()),
            }
        }
        boxed(kind, &body)
    }

    fn track(table: &[u8]) -> Vec<u8> {
        let stbl = boxed(b"stbl", &[boxed(b"stsd", b"desc"), table.to_vec()].concat());
        boxed(b"trak", &boxed(b"mdia", &boxed(b"minf", &stbl)))
    }

    /// A file with two tracks whose chunks are the words in `media`, index last.
    fn file(kinds: [&[u8; 4]; 2]) -> (Vec<u8>, Vec<&'static [u8]>) {
        let chunks: Vec<&[u8]> = vec![b"video-one", b"sound-one", b"video-two", b"sound-two"];
        let mut out = boxed(b"ftyp", b"isom");
        let mut starts = Vec::new();
        let mut media = Vec::new();
        for chunk in &chunks {
            starts.push((out.len() + 8 + media.len()) as u64);
            media.extend_from_slice(chunk);
        }
        out.extend(boxed(b"mdat", &media));
        let tracks = [
            track(&table(kinds[0], &[starts[0], starts[2]])),
            track(&table(kinds[1], &[starts[1], starts[3]])),
        ];
        out.extend(boxed(
            b"moov",
            &[boxed(b"mvhd", b"head"), tracks.concat()].concat(),
        ));
        (out, chunks)
    }

    fn moved(src: &[u8]) -> Option<Vec<u8>> {
        let mut src = Cursor::new(src);
        let len = src.get_ref().len() as u64;
        let layout = layout(&mut src, len).unwrap()?;
        let mut out = Vec::new();
        write(&mut src, &layout, &mut out).unwrap();
        Some(out)
    }

    fn tables<'a>(atom: &Atom<'a>, found: &mut Vec<Vec<u64>>) {
        if CONTAINERS.contains(&atom.kind) {
            for child in atoms(atom.body).unwrap() {
                tables(&child, found);
            }
        } else if is_table(atom.kind) {
            found.push(offsets(atom).unwrap());
        }
    }

    fn check(kinds: [&[u8; 4]; 2]) {
        let (src, chunks) = file(kinds);
        let out = moved(&src).unwrap();
        assert_eq!(out.len(), src.len());

        let top = atoms(&out).unwrap();
        let order: Vec<&[u8; 4]> = top.iter().map(|a| &a.kind).collect();
        assert_eq!(order, [b"ftyp", b"moov", b"mdat"]);

        let mut found = Vec::new();
        tables(&top[1], &mut found);
        let at = |o: u64, chunk: &[u8]| &out[o as usize..o as usize + chunk.len()] == chunk;
        assert!(at(found[0][0], chunks[0]) && at(found[0][1], chunks[2]));
        assert!(at(found[1][0], chunks[1]) && at(found[1][1], chunks[3]));
    }

    #[test]
    fn offsets_follow_the_media() {
        check([b"stco", b"stco"]);
        check([b"co64", b"stco"]);
    }

    #[test]
    fn a_dropped_track_leaves_the_others_as_they_were() {
        let (src, chunks) = file([b"stco", b"co64"]);
        let path = std::env::temp_dir().join(format!("crystoleum-drop-{}.mp4", std::process::id()));
        std::fs::write(&path, &src).unwrap();
        drop_tracks(&path, &[0]).unwrap();
        let out = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        let top = atoms(&out).unwrap();
        let mut found = Vec::new();
        tables(&top[2], &mut found);
        assert_eq!(found.len(), 1);
        let at = found[0][0] as usize;
        assert_eq!(&out[at..at + chunks[1].len()], chunks[1]);
    }

    #[test]
    fn index_in_front_is_left_alone() {
        let (src, _) = file([b"stco", b"stco"]);
        let out = moved(&src).unwrap();
        assert!(moved(&out).is_none());
    }

    #[test]
    fn fragmented_and_broken_files_are_left_alone() {
        let (mut src, _) = file([b"stco", b"stco"]);
        src.extend(boxed(b"moof", b"frag"));
        assert!(moved(&src).is_none());
        assert!(moved(&src[..src.len() - 20]).is_none());
    }

    #[test]
    fn offsets_past_four_gigabytes_widen_the_table() {
        let near = u64::from(u32::MAX) - 10;
        let moov = [
            track(&table(b"stco", &[100, near])),
            track(&table(b"co64", &[7])),
        ]
        .concat();
        let out = moved_index(&moov).unwrap();
        assert_eq!(out.len(), moov.len() + 8 + 2 * 4);

        let mut found = Vec::new();
        tables(&atoms(&out).unwrap()[0], &mut found);
        let shift = out.len() as u64;
        assert_eq!(found, [vec![100 + shift, near + shift], vec![7 + shift]]);
        assert!(!out.windows(4).any(|w| w == b"stco"));
    }
}
