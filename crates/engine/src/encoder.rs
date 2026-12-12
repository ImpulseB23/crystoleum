use std::mem::ManuallyDrop;

use windows::Win32::Media::MediaFoundation::{
    CODECAPI_AVEncAdaptiveMode, CODECAPI_AVEncCommonBufferSize, CODECAPI_AVEncCommonMaxBitRate,
    CODECAPI_AVEncCommonMeanBitRate, CODECAPI_AVEncCommonQualityVsSpeed,
    CODECAPI_AVEncCommonRateControlMode, CODECAPI_AVEncH264CABACEnable,
    CODECAPI_AVEncMPVDefaultBPictureCount, CODECAPI_AVEncMPVGOPSize,
    CODECAPI_AVEncVideoForceKeyFrame, CODECAPI_AVEncVideoMaxQP, CODECAPI_AVEncVideoMinQP,
    CODECAPI_AVLowLatencyMode, CODECAPI_AVScenarioInfo, ICodecAPI, IMFActivate,
    IMFMediaEventGenerator, IMFMediaType, IMFSample, IMFTransform, METransformDrainComplete,
    METransformHaveOutput, METransformNeedInput, MF_E_TRANSFORM_NEED_MORE_INPUT,
    MF_E_TRANSFORM_STREAM_CHANGE, MF_EVENT_FLAG_NONE, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE,
    MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE,
    MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MF_MT_TRANSFER_FUNCTION, MF_MT_VIDEO_NOMINAL_RANGE,
    MF_MT_VIDEO_PRIMARIES, MF_MT_YUV_MATRIX, MF_SA_D3D11_AWARE, MF_TRANSFORM_ASYNC,
    MF_TRANSFORM_ASYNC_UNLOCK, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
    MFMediaType_Video, MFNominalRange_16_235, MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_ADAPTER_LUID,
    MFT_ENUM_FLAG, MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER,
    MFT_FRIENDLY_NAME_Attribute, MFT_MESSAGE_COMMAND_DRAIN, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
    MFT_MESSAGE_NOTIFY_END_OF_STREAM, MFT_MESSAGE_NOTIFY_START_OF_STREAM,
    MFT_MESSAGE_SET_D3D_MANAGER, MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_PROVIDES_SAMPLES,
    MFT_REGISTER_TYPE_INFO, MFTEnumEx, MFVideoFormat_A2R10G10B10, MFVideoFormat_AV1,
    MFVideoFormat_H264, MFVideoFormat_HEVC, MFVideoFormat_NV12, MFVideoFormat_P010,
    MFVideoInterlace_Progressive, MFVideoPrimaries_BT709, MFVideoTransFunc_709,
    MFVideoTransferMatrix_BT709, eAVEncAV1VProfile_Main_420_8, eAVEncAV1VProfile_Main_420_10,
    eAVEncCommonRateControlMode_CBR, eAVEncCommonRateControlMode_PeakConstrainedVBR,
    eAVEncH264VProfile_High, eAVEncH265VProfile_Main_420_8, eAVEncH265VProfile_Main_420_10,
    eAVEncH265VProfile_Main_444_10,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Variant::{VARIANT, VT_UI4};
use windows::core::{Error, GUID, Interface, PWSTR, Result};

use crate::Runtime;
use crate::d3d::Gpu;

/// How the video is compressed. The newer two need less data for the same picture, but fewer
/// programs and devices can play them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    H264,
    Hevc,
    Av1,
}

impl Codec {
    pub(crate) fn subtype(self) -> GUID {
        match self {
            Self::H264 => MFVideoFormat_H264,
            Self::Hevc => MFVideoFormat_HEVC,
            Self::Av1 => MFVideoFormat_AV1,
        }
    }

    pub(crate) fn from_subtype(subtype: GUID) -> Option<Self> {
        [Self::H264, Self::Hevc, Self::Av1]
            .into_iter()
            .find(|codec| codec.subtype() == subtype)
    }

    /// An H.264 quantizer on this codec's own scale: HEVC shares H.264's 0 to 51, and AV1
    /// encoders take 0 to 63 for the same range of quality.
    fn quantizer(self, h264: u32) -> u32 {
        match self {
            Self::H264 | Self::Hevc => h264,
            Self::Av1 => (h264 * 63 + 25) / 51,
        }
    }

    /// Share of H.264's bitrate this codec needs for the same picture, as measured with this
    /// computer's kind of encoders on game footage: AV1 at 8.2 Mbps matched H.264 at 11.4.
    pub(crate) fn bitrate_factor(self) -> f64 {
        match self {
            Self::H264 => 1.0,
            Self::Hevc => 0.85,
            Self::Av1 => 0.7,
        }
    }

    /// The profile for a bit depth and colour resolution. Eight bits with colour at half
    /// resolution is what everything plays; the others are for footage that gets edited.
    pub(crate) fn profile(self, ten_bit: bool, full_chroma: bool) -> u32 {
        match (self, ten_bit, full_chroma) {
            (Self::H264, ..) => eAVEncH264VProfile_High.0 as u32,
            (Self::Hevc, false, false) => eAVEncH265VProfile_Main_420_8.0 as u32,
            (Self::Hevc, true, false) => eAVEncH265VProfile_Main_420_10.0 as u32,
            (Self::Hevc, _, true) => eAVEncH265VProfile_Main_444_10.0 as u32,
            (Self::Av1, false, _) => eAVEncAV1VProfile_Main_420_8.0 as u32,
            (Self::Av1, true, _) => eAVEncAV1VProfile_Main_420_10.0 as u32,
        }
    }

    /// Graphics cards keep colour at full resolution in HEVC only, and there in ten bits.
    pub fn has_full_chroma(self) -> bool {
        self == Self::Hevc
    }

    /// Graphics cards encode 10-bit in the two newer codecs only.
    pub fn has_ten_bit(self) -> bool {
        self != Self::H264
    }
}

/// The codecs this computer can encode on its graphics card.
pub fn codecs() -> Vec<Codec> {
    let Ok(_runtime) = Runtime::start() else {
        return Vec::new();
    };
    [Codec::H264, Codec::Hevc, Codec::Av1]
        .into_iter()
        .filter(|codec| hardware_encoders(*codec).is_ok_and(|list| !list.is_empty()))
        .collect()
}

/// The tuning settings this computer's encoder for `codec` accepts, by name. For diagnostics:
/// which of them exist differs between graphics cards and drivers.
pub fn encoder_settings(codec: Codec) -> Vec<&'static str> {
    let known = [
        ("quality vs speed", CODECAPI_AVEncCommonQualityVsSpeed),
        ("low latency mode", CODECAPI_AVLowLatencyMode),
        ("adaptive mode", CODECAPI_AVEncAdaptiveMode),
        ("b-frame count", CODECAPI_AVEncMPVDefaultBPictureCount),
        ("minimum qp", CODECAPI_AVEncVideoMinQP),
        ("maximum qp", CODECAPI_AVEncVideoMaxQP),
        ("buffer size", CODECAPI_AVEncCommonBufferSize),
        ("scenario", CODECAPI_AVScenarioInfo),
        ("cabac", CODECAPI_AVEncH264CABACEnable),
    ];
    let Ok(_runtime) = Runtime::start() else {
        return Vec::new();
    };
    let Some(activate) = hardware_encoders(codec)
        .ok()
        .and_then(|list| list.into_iter().next())
    else {
        return Vec::new();
    };
    let supported = (|| {
        let mft: IMFTransform = unsafe { activate.ActivateObject().ok()? };
        let codec = mft.cast::<ICodecAPI>().ok()?;
        Some(
            known
                .iter()
                .filter(|(_, api)| unsafe { codec.IsSupported(api) }.is_ok())
                .map(|(name, _)| *name)
                .collect(),
        )
    })();
    let _ = unsafe { activate.ShutdownObject() };
    supported.unwrap_or_default()
}

#[derive(Clone)]
pub struct EncoderConfig {
    pub codec: Codec,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub rate: RateControl,
    /// Ten bits per colour channel instead of eight, which keeps smooth gradients from banding.
    pub ten_bit: bool,
    /// Colour at the full resolution of the picture instead of half of it (4:4:4 instead of
    /// 4:2:0), which keeps thin coloured edges and text sharp.
    pub full_chroma: bool,
}

impl EncoderConfig {
    /// The uncompressed frames the encoder is fed.
    pub(crate) fn pixel_format(&self) -> GUID {
        match (self.ten_bit, self.full_chroma) {
            (false, false) => MFVideoFormat_NV12,
            (true, false) => MFVideoFormat_P010,
            // The encoder turns this into 4:4:4 itself: nothing else on the card writes that
            // format. It takes it in ten bits only.
            (_, true) => MFVideoFormat_A2R10G10B10,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RateControl {
    /// Quality-targeted variable bitrate. `qp` is the quantizer the encoder may not go below, on
    /// H.264's scale whatever the codec (lower looks better; 18-26 is the useful range), so simple scenes stay small, and
    /// `max_bitrate` bounds complex ones.
    Quality { qp: u32, max_bitrate: u32 },
    /// Constant bitrate, for predictable file sizes.
    Cbr { bitrate: u32 },
}

impl RateControl {
    /// Upper bound on the stream's bitrate, used for container metadata and memory estimates.
    pub fn max_bitrate(self) -> u32 {
        match self {
            Self::Quality { max_bitrate, .. } => max_bitrate,
            Self::Cbr { bitrate } => bitrate,
        }
    }
}

pub enum Event {
    NeedInput,
    HaveOutput,
    DrainComplete,
}

/// Hardware encoder MFT driven through the async MFT event model.
pub struct Encoder {
    activate: IMFActivate,
    mft: IMFTransform,
    codec: ICodecAPI,
    events: IMFMediaEventGenerator,
    provides_samples: bool,
    output_size: u32,
    pub name: String,
}

impl Encoder {
    /// Picks the first hardware encoder on the same adapter as `gpu` that accepts the config.
    pub fn new(gpu: &Gpu, cfg: &EncoderConfig) -> Result<Self> {
        let mut last_err = None;
        for activate in hardware_encoders(cfg.codec)? {
            if let Ok(luid) = unsafe { activate.GetUINT64(&MFT_ENUM_ADAPTER_LUID) }
                && luid != gpu.adapter_luid
            {
                continue;
            }
            match Self::open(&activate, gpu, cfg) {
                Ok(enc) => {
                    log::info!(
                        "encoding with {}",
                        friendly_name(&activate).unwrap_or_default()
                    );
                    return Ok(enc);
                }
                Err(e) => {
                    log::warn!(
                        "{} didn't open: {e}",
                        friendly_name(&activate).unwrap_or_default()
                    );
                    let _ = unsafe { activate.ShutdownObject() };
                    last_err = Some(e);
                }
            }
        }
        Err(last_err.unwrap_or_else(|| {
            Error::new(
                windows::Win32::Foundation::E_FAIL,
                "the graphics card has no encoder for this codec",
            )
        }))
    }

    fn open(activate: &IMFActivate, gpu: &Gpu, cfg: &EncoderConfig) -> Result<Self> {
        let name = friendly_name(activate).unwrap_or_else(|| "unknown encoder".into());
        let mft: IMFTransform = unsafe { activate.ActivateObject()? };

        let attrs = unsafe { mft.GetAttributes()? };
        let is_async = unsafe { attrs.GetUINT32(&MF_TRANSFORM_ASYNC) }.unwrap_or(0) != 0;
        let d3d_aware = unsafe { attrs.GetUINT32(&MF_SA_D3D11_AWARE) }.unwrap_or(0) != 0;
        if !is_async || !d3d_aware {
            return Err(Error::new(
                windows::Win32::Foundation::E_NOTIMPL,
                "encoder is not async + D3D11 aware",
            ));
        }
        unsafe {
            attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
            mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, gpu.manager.as_raw() as usize)?;
        }

        // Rate control has to be set before the media types.
        let codec = mft.cast::<ICodecAPI>()?;
        let mode = &CODECAPI_AVEncCommonRateControlMode;
        match cfg.rate {
            RateControl::Quality { qp, max_bitrate } => {
                // The dedicated quality mode ignores the bitrate cap on NVIDIA's MFT (measured
                // 130 Mbps against a 50 Mbps cap). Peak-constrained VBR with a QP floor behaves
                // the same on easy content and holds the cap on hard content.
                set_u32(
                    &codec,
                    mode,
                    eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32,
                )?;
                set_u32(&codec, &CODECAPI_AVEncCommonMeanBitRate, max_bitrate)?;
                set_u32(&codec, &CODECAPI_AVEncCommonMaxBitRate, max_bitrate)?;
                // Without the floor the stream is still capped, just larger on simple scenes.
                if unsafe { codec.IsSupported(&CODECAPI_AVEncVideoMinQP) }.is_ok() {
                    set_u32(&codec, &CODECAPI_AVEncVideoMinQP, cfg.codec.quantizer(qp))?;
                }
            }
            RateControl::Cbr { bitrate } => {
                set_u32(&codec, mode, eAVEncCommonRateControlMode_CBR.0 as u32)?;
                set_u32(&codec, &CODECAPI_AVEncCommonMeanBitRate, bitrate)?;
            }
        }
        // A keyframe every second lets the replay buffer cut clips on one-second boundaries.
        set_u32(&codec, &CODECAPI_AVEncMPVGOPSize, cfg.fps)?;
        // No B-frames: decode order equals presentation order, which keeps buffer trimming simple.
        // Encoders that don't expose this setting (NVIDIA's MFT) don't emit B-frames through MF.
        if unsafe { codec.IsSupported(&CODECAPI_AVEncMPVDefaultBPictureCount) }.is_ok() {
            set_u32(&codec, &CODECAPI_AVEncMPVDefaultBPictureCount, 0)?;
        }

        unsafe {
            let output = MFCreateMediaType()?;
            output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            output.SetGUID(&MF_MT_SUBTYPE, &cfg.codec.subtype())?;
            output.SetUINT32(&MF_MT_AVG_BITRATE, cfg.rate.max_bitrate())?;
            output.SetUINT32(
                &MF_MT_MPEG2_PROFILE,
                cfg.codec.profile(cfg.ten_bit, cfg.full_chroma),
            )?;
            set_video_format(&output, cfg)?;
            mft.SetOutputType(0, &output, 0)?;

            let input = find_input_type(&mft, &cfg.pixel_format())?;
            set_video_format(&input, cfg)?;
            mft.SetInputType(0, &input, 0)?;
        }

        let info = unsafe { mft.GetOutputStreamInfo(0)? };
        let events = mft.cast::<IMFMediaEventGenerator>()?;
        unsafe {
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        }

        Ok(Self {
            activate: activate.clone(),
            mft,
            codec,
            events,
            provides_samples: info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0,
            output_size: info.cbSize,
            name,
        })
    }

    /// Blocks until the encoder asks for input or has output ready.
    pub fn next_event(&self) -> Result<Option<Event>> {
        let event = unsafe { self.events.GetEvent(MF_EVENT_FLAG_NONE)? };
        let kind = unsafe { event.GetType()? } as i32;
        Ok(match kind {
            k if k == METransformNeedInput.0 => Some(Event::NeedInput),
            k if k == METransformHaveOutput.0 => Some(Event::HaveOutput),
            k if k == METransformDrainComplete.0 => Some(Event::DrainComplete),
            _ => None,
        })
    }

    pub fn push(&self, sample: &IMFSample) -> Result<()> {
        unsafe { self.mft.ProcessInput(0, sample, 0) }
    }

    /// Makes the next frame pushed one that a clip can start on.
    pub fn force_keyframe(&self) -> Result<()> {
        set_u32(&self.codec, &CODECAPI_AVEncVideoForceKeyFrame, 1)
    }

    pub fn pull(&self) -> Result<Option<IMFSample>> {
        let preallocated = if self.provides_samples {
            None
        } else {
            let sample = unsafe { MFCreateSample()? };
            unsafe { sample.AddBuffer(&MFCreateMemoryBuffer(self.output_size)?)? };
            Some(sample)
        };
        let mut buffers = [MFT_OUTPUT_DATA_BUFFER {
            dwStreamID: 0,
            pSample: ManuallyDrop::new(preallocated),
            dwStatus: 0,
            pEvents: ManuallyDrop::new(None),
        }];
        let mut status = 0;
        let result = unsafe { self.mft.ProcessOutput(0, &mut buffers, &mut status) };
        let sample = unsafe { ManuallyDrop::take(&mut buffers[0].pSample) };
        drop(unsafe { ManuallyDrop::take(&mut buffers[0].pEvents) });

        match result {
            Ok(()) => Ok(sample),
            Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(None),
            Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                let output = unsafe { self.mft.GetOutputAvailableType(0, 0)? };
                unsafe { self.mft.SetOutputType(0, &output, 0)? };
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    pub fn output_type(&self) -> Result<IMFMediaType> {
        unsafe { self.mft.GetOutputCurrentType(0) }
    }

    pub fn drain(&self) -> Result<()> {
        unsafe {
            self.mft
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0)?;
            self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // Hardware MFTs hold driver resources until the activation object is shut down.
        let _ = unsafe { self.activate.ShutdownObject() };
    }
}

fn hardware_encoders(codec: Codec) -> Result<Vec<IMFActivate>> {
    enumerate(
        MFT_CATEGORY_VIDEO_ENCODER,
        MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
        Some((MFMediaType_Video, MFVideoFormat_NV12)),
        (MFMediaType_Video, codec.subtype()),
    )
}

/// Registered transforms in `category` that produce `output` (major type, subtype), best first.
pub fn enumerate(
    category: GUID,
    flags: MFT_ENUM_FLAG,
    input: Option<(GUID, GUID)>,
    output: (GUID, GUID),
) -> Result<Vec<IMFActivate>> {
    let info = |(major, subtype)| MFT_REGISTER_TYPE_INFO {
        guidMajorType: major,
        guidSubtype: subtype,
    };
    let input = input.map(info);
    let output = info(output);
    let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    unsafe {
        MFTEnumEx(
            category,
            flags,
            input.as_ref().map(std::ptr::from_ref),
            Some(&output),
            &mut list,
            &mut count,
        )?;
        if list.is_null() {
            return Ok(Vec::new());
        }
        let activates = std::slice::from_raw_parts_mut(list, count as usize)
            .iter_mut()
            .filter_map(Option::take)
            .collect();
        CoTaskMemFree(Some(list as *const _));
        Ok(activates)
    }
}

fn friendly_name(activate: &IMFActivate) -> Option<String> {
    let mut name = PWSTR::null();
    let mut len = 0;
    unsafe {
        activate
            .GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut name, &mut len)
            .ok()?;
        let s = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as *const _));
        s
    }
}

fn find_input_type(mft: &IMFTransform, subtype: &GUID) -> Result<IMFMediaType> {
    // Runs until a match or MF_E_NO_MORE_TYPES ends it as an error.
    let mut i = 0;
    loop {
        let t = unsafe { mft.GetInputAvailableType(0, i)? };
        if unsafe { t.GetGUID(&MF_MT_SUBTYPE)? } == *subtype {
            return Ok(t);
        }
        i += 1;
    }
}

pub fn set_video_format(t: &IMFMediaType, cfg: &EncoderConfig) -> Result<()> {
    unsafe {
        t.SetUINT64(&MF_MT_FRAME_SIZE, pack(cfg.width, cfg.height))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pack(cfg.fps, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        // Must match what the converter writes: BT.709, limited range.
        t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
        t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
    }
    Ok(())
}

/// MFSetAttributeSize / MFSetAttributeRatio are header-only helpers; this is their packing.
pub fn pack(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | lo as u64
}

fn set_u32(codec: &ICodecAPI, api: &GUID, value: u32) -> Result<()> {
    let mut v = VARIANT::default();
    unsafe {
        let inner = &mut *v.Anonymous.Anonymous;
        inner.vt = VT_UI4;
        inner.Anonymous.ulVal = value;
        codec.SetValue(api, &v)
    }
}

/// The codecs this computer's graphics card encodes in 10-bit, found by opening each encoder.
pub fn ten_bit_codecs() -> Vec<Codec> {
    opening([Codec::Hevc, Codec::Av1], false)
}

/// The codecs it encodes with colour at full resolution.
pub fn full_chroma_codecs() -> Vec<Codec> {
    opening([Codec::Hevc], true)
}

fn opening<const N: usize>(codecs: [Codec; N], full_chroma: bool) -> Vec<Codec> {
    let Ok(_runtime) = Runtime::start() else {
        return Vec::new();
    };
    let Ok(gpu) = Gpu::new() else {
        return Vec::new();
    };
    codecs
        .into_iter()
        .filter(|&codec| {
            let config = EncoderConfig {
                codec,
                width: 1920,
                height: 1080,
                fps: 60,
                rate: RateControl::Cbr {
                    bitrate: 10_000_000,
                },
                ten_bit: true,
                full_chroma,
            };
            Encoder::new(&gpu, &config).is_ok()
        })
        .collect()
}

/// The picture formats this computer's encoder for `codec` takes when asked for `profile`
/// (`None`: the profile recordings use), as four-letter codes. Empty if it refuses the profile.
/// For diagnostics: which formats exist decides whether full colour detail can be recorded.
pub fn encoder_inputs(codec: Codec, profile: Option<u32>) -> Vec<String> {
    let Ok(_runtime) = Runtime::start() else {
        return Vec::new();
    };
    let Ok(gpu) = Gpu::new() else {
        return Vec::new();
    };
    let Some(activate) = hardware_encoders(codec)
        .ok()
        .and_then(|list| list.into_iter().next())
    else {
        return Vec::new();
    };
    let cfg = EncoderConfig {
        codec,
        width: 1920,
        height: 1080,
        fps: 60,
        rate: RateControl::Cbr {
            bitrate: 10_000_000,
        },
        ten_bit: false,
        full_chroma: false,
    };
    let formats = (|| unsafe {
        let mft: IMFTransform = activate.ActivateObject().ok()?;
        let attrs = mft.GetAttributes().ok()?;
        attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1).ok()?;
        mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, gpu.manager.as_raw() as usize)
            .ok()?;
        let output = MFCreateMediaType().ok()?;
        output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok()?;
        output.SetGUID(&MF_MT_SUBTYPE, &codec.subtype()).ok()?;
        output.SetUINT32(&MF_MT_AVG_BITRATE, 10_000_000).ok()?;
        output
            .SetUINT32(
                &MF_MT_MPEG2_PROFILE,
                profile.unwrap_or(codec.profile(false, false)),
            )
            .ok()?;
        set_video_format(&output, &cfg).ok()?;
        mft.SetOutputType(0, &output, 0).ok()?;
        let mut found = Vec::new();
        while let Ok(t) = mft.GetInputAvailableType(0, found.len() as u32) {
            let code = t.GetGUID(&MF_MT_SUBTYPE).ok()?.data1.to_le_bytes();
            found.push(String::from_utf8_lossy(&code).into_owned());
        }
        Some(found)
    })();
    let _ = unsafe { activate.ShutdownObject() };
    formats.unwrap_or_default()
}
