//! Putting a different sound track into a video file without touching the picture.

use std::path::Path;

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Media::MediaFoundation::{
    IMFSample, IMFSinkWriter, IMFSourceReader, MF_MT_MAJOR_TYPE, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_TRANSCODE_CONTAINERTYPE, MFCreateAttributes, MFCreateSinkWriterFromURL,
    MFCreateSourceReaderFromURL, MFMediaType_Audio, MFMediaType_Video,
    MFTranscodeContainerType_MPEG4,
};
use windows::core::{Error, HSTRING, Result};

use crate::Runtime;

const ALL_STREAMS: u32 = 0xFFFF_FFFE;

/// One stream of a file, read as it is stored: nothing is decoded.
struct Stream {
    reader: IMFSourceReader,
    index: u32,
    /// The stream it's written to.
    out: u32,
    /// The next sample and its time, or `None` once the stream has ended.
    next: Option<(i64, IMFSample)>,
}

impl Stream {
    /// Opens the `nth` stream of `kind` in `path` and adds a matching stream to `writer`.
    unsafe fn open(
        path: &Path,
        kind: windows::core::GUID,
        nth: usize,
        writer: &IMFSinkWriter,
    ) -> Result<Self> {
        unsafe {
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)?;
            let index = if kind == MFMediaType_Audio {
                crate::share::audio_streams(&reader).get(nth).copied()
            } else {
                (0..)
                    .map_while(|index| reader.GetNativeMediaType(index, 0).ok().map(|t| (index, t)))
                    .filter(|(_, native)| native.GetGUID(&MF_MT_MAJOR_TYPE) == Ok(kind))
                    .map(|(index, _)| index)
                    .nth(nth)
            }
            .ok_or_else(|| Error::new(E_FAIL, "the file has no such track"))?;
            let native = reader.GetNativeMediaType(index, 0)?;
            reader.SetStreamSelection(ALL_STREAMS, false)?;
            reader.SetStreamSelection(index, true)?;
            // The same type in and out: the samples pass through as they are.
            let out = writer.AddStream(&native)?;
            writer.SetInputMediaType(out, &native, None)?;
            Ok(Self {
                reader,
                index,
                out,
                next: None,
            })
        }
    }

    unsafe fn advance(&mut self) -> Result<()> {
        unsafe {
            self.next = loop {
                let (mut flags, mut time, mut sample) = (0, 0, None);
                self.reader.ReadSample(
                    self.index,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut time),
                    Some(&mut sample),
                )?;
                if let Some(sample) = sample {
                    break Some((time, sample));
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break None;
                }
            };
            Ok(())
        }
    }
}

/// Writes `video` to `dst` with the sound tracks of `audio`, all of them, in place of its own.
/// Neither is re-encoded, so the picture is exactly what it was.
pub fn replace_audio(video: &Path, audio: &Path, dst: &Path) -> Result<()> {
    let _runtime = Runtime::start()?;
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.expect("MFCreateAttributes succeeded without attributes");
        attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
        let writer = MFCreateSinkWriterFromURL(&HSTRING::from(dst.as_os_str()), None, &attrs)?;

        let mut streams = vec![Stream::open(video, MFMediaType_Video, 0, &writer)?];
        while let Ok(stream) = Stream::open(audio, MFMediaType_Audio, streams.len() - 1, &writer) {
            streams.push(stream);
        }
        if streams.len() < 2 {
            return Err(Error::new(E_FAIL, "there is no sound to put in"));
        }
        writer.BeginWriting()?;
        for stream in &mut streams {
            stream.advance()?;
        }
        // Written in time order, the way a player reads them, and only for as long as there
        // is picture: the file is the video's length whatever the sound's is.
        while streams[0].next.is_some() {
            let stream = streams
                .iter_mut()
                .filter(|stream| stream.next.is_some())
                .min_by_key(|stream| stream.next.as_ref().map(|(time, _)| *time))
                .expect("the video stream has a sample");
            let (_, sample) = stream
                .next
                .take()
                .expect("only streams with a sample are picked");
            writer.WriteSample(stream.out, &sample)?;
            stream.advance()?;
        }
        for stream in &streams {
            writer.NotifyEndOfSegment(stream.out)?;
        }
        writer.Finalize()
    }
}

/// Writes sound track `nth` of `src` to `dst` as a sound-only file, as it is stored.
pub fn copy_audio_track(src: &Path, nth: usize, dst: &Path) -> Result<()> {
    let _runtime = Runtime::start()?;
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.expect("MFCreateAttributes succeeded without attributes");
        attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
        let writer = MFCreateSinkWriterFromURL(&HSTRING::from(dst.as_os_str()), None, &attrs)?;
        let mut stream = Stream::open(src, MFMediaType_Audio, nth, &writer)?;
        writer.BeginWriting()?;
        stream.advance()?;
        while let Some((_, sample)) = stream.next.take() {
            writer.WriteSample(stream.out, &sample)?;
            stream.advance()?;
        }
        writer.Finalize()
    }
}
