use std::mem::ManuallyDrop;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_TEX2D_ARRAY_VPOV,
    D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_VIDEO_COLOR, D3D11_VIDEO_COLOR_0, D3D11_VIDEO_COLOR_RGBA,
    D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, D3D11_VIDEO_PROCESSOR_CONTENT_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0,
    D3D11_VIDEO_PROCESSOR_STREAM, D3D11_VIDEO_USAGE_OPTIMAL_SPEED, D3D11_VPIV_DIMENSION_TEXTURE2D,
    D3D11_VPOV_DIMENSION_TEXTURE2D, D3D11_VPOV_DIMENSION_TEXTURE2DARRAY, ID3D11Device,
    ID3D11DeviceContext, ID3D11Texture2D, ID3D11VideoContext1, ID3D11VideoDevice,
    ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator, ID3D11VideoProcessorInputView,
    ID3D11VideoProcessorOutputView,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_TYPE,
    DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_RATIONAL,
    DXGI_SAMPLE_DESC,
};
use windows::core::{Interface, Result};

use crate::d3d::Gpu;

/// Converts captured BGRA frames to the encoder's pixel format and scales them to the output size.
/// Scaling to fill the output (instead of fitting) is what turns a 4:3 capture into stretched 16:9.
pub struct Converter {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    video_device: ID3D11VideoDevice,
    video_context: ID3D11VideoContext1,
    out_size: (u32, u32),
    fps: u32,
    stretch: bool,
    output: DXGI_COLOR_SPACE_TYPE,
    input: Option<Input>,
    outputs: Vec<(ID3D11Texture2D, u32, ID3D11VideoProcessorOutputView)>,
}

struct Input {
    size: (u32, u32),
    texture: ID3D11Texture2D,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    view: ID3D11VideoProcessorInputView,
}

impl Converter {
    /// For the encoder: video colours, BT.709 limited range. With `rgb` the colours stay as
    /// captured, for an encoder that converts them itself.
    pub fn new(
        gpu: &Gpu,
        out_size: (u32, u32),
        fps: u32,
        stretch: bool,
        rgb: bool,
    ) -> Result<Self> {
        let output = if rgb {
            DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709
        } else {
            DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709
        };
        Self::with_output(gpu, out_size, fps, stretch, output)
    }

    /// For showing on screen: scales only and leaves the colours as captured.
    pub fn scaler(gpu: &Gpu, out_size: (u32, u32), fps: u32) -> Result<Self> {
        Self::with_output(
            gpu,
            out_size,
            fps,
            false,
            DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
        )
    }

    fn with_output(
        gpu: &Gpu,
        out_size: (u32, u32),
        fps: u32,
        stretch: bool,
        output: DXGI_COLOR_SPACE_TYPE,
    ) -> Result<Self> {
        Ok(Self {
            device: gpu.device.clone(),
            context: gpu.context.clone(),
            video_device: gpu.device.cast()?,
            video_context: gpu.context.cast()?,
            out_size,
            fps,
            stretch,
            output,
            input: None,
            outputs: Vec::new(),
        })
    }

    /// Copies the captured texture into our own surface so the capture buffer can be released
    /// right away. The copy also serves as the source for repeated frames when the screen is idle.
    pub fn load(&mut self, src: &ID3D11Texture2D, size: (u32, u32)) -> Result<()> {
        if self.input.as_ref().is_none_or(|i| i.size != size) {
            self.input = Some(self.create_input(size)?);
            // Output views belong to the old enumerator.
            self.outputs.clear();
        }
        let input = self.input.as_ref().expect("input was just created");
        let region = D3D11_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: size.0,
            bottom: size.1,
            back: 1,
        };
        unsafe {
            self.context
                .CopySubresourceRegion(&input.texture, 0, 0, 0, 0, src, 0, Some(&region))
        };
        Ok(())
    }

    pub fn has_input(&self) -> bool {
        self.input.is_some()
    }

    /// Renders the last loaded frame into `dst`, which may be one slice of a texture array.
    pub fn render(&mut self, dst: &ID3D11Texture2D, subresource: u32) -> Result<()> {
        let view = self.output_view(dst, subresource)?;
        let input = self.input.as_ref().expect("render called before load");
        let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            pInputSurface: ManuallyDrop::new(Some(input.view.clone())),
            ..Default::default()
        };
        let result = unsafe {
            self.video_context.VideoProcessorBlt(
                &input.processor,
                &view,
                0,
                std::slice::from_ref(&stream),
            )
        };
        unsafe { ManuallyDrop::drop(&mut stream.pInputSurface) };
        result
    }

    fn create_input(&self, size: (u32, u32)) -> Result<Input> {
        let texture = unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: size.0,
                Height: size.1,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut texture = None;
            self.device
                .CreateTexture2D(&desc, None, Some(&mut texture))?;
            texture.expect("CreateTexture2D succeeded without a texture")
        };

        let rate = DXGI_RATIONAL {
            Numerator: self.fps,
            Denominator: 1,
        };
        let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: size.0,
            InputHeight: size.1,
            OutputFrameRate: rate,
            OutputWidth: self.out_size.0,
            OutputHeight: self.out_size.1,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
        };
        let enumerator = unsafe { self.video_device.CreateVideoProcessorEnumerator(&content)? };
        let processor = unsafe { self.video_device.CreateVideoProcessor(&enumerator, 0)? };

        let view = unsafe {
            let desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPIV {
                        MipSlice: 0,
                        ArraySlice: 0,
                    },
                },
            };
            let mut view = None;
            self.video_device.CreateVideoProcessorInputView(
                &texture,
                &enumerator,
                &desc,
                Some(&mut view),
            )?;
            view.expect("CreateVideoProcessorInputView succeeded without a view")
        };

        let source = RECT {
            left: 0,
            top: 0,
            right: size.0 as i32,
            bottom: size.1 as i32,
        };
        let dest = if self.stretch {
            full(self.out_size)
        } else {
            fit(size, self.out_size)
        };
        let black = D3D11_VIDEO_COLOR {
            Anonymous: D3D11_VIDEO_COLOR_0 {
                RGBA: D3D11_VIDEO_COLOR_RGBA {
                    R: 0.0,
                    G: 0.0,
                    B: 0.0,
                    A: 1.0,
                },
            },
        };
        unsafe {
            let vc = &self.video_context;
            vc.VideoProcessorSetStreamFrameFormat(
                &processor,
                0,
                D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            );
            // Drivers apply their own "enhancements" (sharpening, denoise) unless told not to.
            vc.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            vc.VideoProcessorSetStreamSourceRect(&processor, 0, true, Some(&source));
            vc.VideoProcessorSetStreamDestRect(&processor, 0, true, Some(&dest));
            vc.VideoProcessorSetOutputBackgroundColor(&processor, false, &black);
            vc.VideoProcessorSetStreamColorSpace1(
                &processor,
                0,
                DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
            );
            vc.VideoProcessorSetOutputColorSpace1(&processor, self.output);
        }

        Ok(Input {
            size,
            texture,
            enumerator,
            processor,
            view,
        })
    }

    fn output_view(
        &mut self,
        dst: &ID3D11Texture2D,
        subresource: u32,
    ) -> Result<ID3D11VideoProcessorOutputView> {
        if let Some((_, _, view)) = self
            .outputs
            .iter()
            .find(|(t, s, _)| t == dst && *s == subresource)
        {
            return Ok(view.clone());
        }
        let input = self.input.as_ref().expect("output_view called before load");
        let mut tex_desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { dst.GetDesc(&mut tex_desc) };
        let desc = if tex_desc.ArraySize > 1 {
            D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2DARRAY,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2DArray: D3D11_TEX2D_ARRAY_VPOV {
                        MipSlice: 0,
                        FirstArraySlice: subresource,
                        ArraySize: 1,
                    },
                },
            }
        } else {
            D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                },
            }
        };
        let mut view = None;
        unsafe {
            self.video_device.CreateVideoProcessorOutputView(
                dst,
                &input.enumerator,
                &desc,
                Some(&mut view),
            )?
        };
        let view = view.expect("CreateVideoProcessorOutputView succeeded without a view");
        self.outputs.push((dst.clone(), subresource, view.clone()));
        Ok(view)
    }
}

fn full(size: (u32, u32)) -> RECT {
    RECT {
        left: 0,
        top: 0,
        right: size.0 as i32,
        bottom: size.1 as i32,
    }
}

/// Largest rect with the source aspect ratio that fits in `out`, centered (letterbox/pillarbox).
fn fit(src: (u32, u32), out: (u32, u32)) -> RECT {
    let (sw, sh) = (src.0 as u64, src.1 as u64);
    let (ow, oh) = (out.0 as u64, out.1 as u64);
    let (w, h) = if sw * oh > ow * sh {
        (ow, sh * ow / sw)
    } else {
        (sw * oh / sh, oh)
    };
    // NV12 chroma is subsampled 2x2, so keep the rect on even pixels.
    let (w, h) = (w & !1, h & !1);
    let left = ((ow - w) / 2) & !1;
    let top = ((oh - h) / 2) & !1;
    RECT {
        left: left as i32,
        top: top as i32,
        right: (left + w) as i32,
        bottom: (top + h) as i32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(r: RECT) -> (i32, i32, i32, i32) {
        (r.left, r.top, r.right, r.bottom)
    }

    #[test]
    fn fit_pillarboxes_4_3_into_16_9() {
        assert_eq!(rect(fit((1280, 960), (2560, 1440))), (320, 0, 2240, 1440));
    }

    #[test]
    fn fit_same_aspect_fills() {
        assert_eq!(rect(fit((1920, 1080), (2560, 1440))), (0, 0, 2560, 1440));
    }

    #[test]
    fn fit_letterboxes_ultrawide() {
        assert_eq!(rect(fit((3440, 1440), (2560, 1440))), (0, 184, 2560, 1254));
    }
}
