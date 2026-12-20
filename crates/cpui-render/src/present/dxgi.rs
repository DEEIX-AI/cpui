//! Presentation through a DXGI flip-model swap chain, which desktop composition takes whole and
//! in step with the display, instead of a GDI copy that can land partway through a refresh.

#![allow(unsafe_code)] // Direct3D and DXGI calls

use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_MWA_NO_ALT_ENTER, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
    IDXGIAdapter, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1,
};
use windows::core::{BOOL, Interface};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use crate::draw::canvas::Canvas;
use crate::region::Region;

/// A swap chain showing the frames drawn on the CPU, presented in step with the display.
pub(crate) struct Dxgi {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swap_chain: IDXGISwapChain1,
    /// The texture each frame is uploaded into before it is copied to the back buffer.
    texture: ID3D11Texture2D,
    /// `width * height` `0xAARRGGBB` pixels, top row first.
    pixels: Vec<u32>,
    width: u32,
    height: u32,
    /// Whether `pixels` holds the last frame presented, for partial painting.
    drawn: bool,
}

impl Dxgi {
    /// Creates a flip-model swap chain for `window` at `width` × `height` physical pixels, or
    /// `None` if the system cannot provide one.
    pub(crate) fn new(window: &Window, width: u32, height: u32) -> Option<Dxgi> {
        let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        let hwnd = HWND(handle.hwnd.get() as _);
        let (width, height) = (width.max(1), height.max(1));
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        // SAFETY: the out parameters are valid, no adapter or software module is given, and the
        // feature levels are a static slice of levels.
        unsafe {
            D3D11CreateDevice(
                None::<&IDXGIAdapter>,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[
                    D3D_FEATURE_LEVEL_11_0,
                    D3D_FEATURE_LEVEL_10_1,
                    D3D_FEATURE_LEVEL_10_0,
                ]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .ok()?;
        }
        let (device, context) = (device?, context?);
        // SAFETY: the device is live; the casts and parent lookups are COM calls on it.
        let factory: IDXGIFactory2 = unsafe {
            let dxgi: IDXGIDevice = device.cast().ok()?;
            let adapter = dxgi.GetAdapter().ok()?;
            adapter.GetParent().ok()?
        };
        let desc = swap_chain_desc(width, height);
        // SAFETY: `hwnd` is the live window's, and the device and descriptor are valid for the
        // call. Alt+Enter does not take the window full screen behind the app's back.
        let swap_chain = unsafe {
            let chain = factory.CreateSwapChainForHwnd(&device, hwnd, &desc, None, None).ok()?;
            let _ = factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER);
            chain
        };
        let texture = create_texture(&device, width, height)?;
        Some(Dxgi {
            device,
            context,
            swap_chain,
            texture,
            pixels: vec![0; width as usize * height as usize],
            width,
            height,
            drawn: false,
        })
    }

    /// Sizes the swap chain and its texture anew; returns whether they took the new size.
    pub(crate) fn resize(&mut self, width: u32, height: u32) -> bool {
        let (width, height) = (width.max(1), height.max(1));
        if (width, height) == (self.width, self.height) {
            return true;
        }
        // SAFETY: no back buffer reference is held between frames; the sizes and format are
        // those the swap chain takes, and the call is made on the window's thread.
        let resized = unsafe {
            self.swap_chain
                .ResizeBuffers(
                    0,
                    width,
                    height,
                    DXGI_FORMAT_UNKNOWN,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )
                .is_ok()
        };
        if !resized {
            return false;
        }
        let Some(texture) = create_texture(&self.device, width, height) else {
            return false;
        };
        self.texture = texture;
        self.pixels = vec![0; width as usize * height as usize];
        self.width = width;
        self.height = height;
        self.drawn = false;
        true
    }

    /// Draws into the buffer (stride equals width) and presents it, waiting for the display's
    /// next refresh. Returns `false` if the device failed and the caller should fall back.
    pub(crate) fn frame(
        &mut self,
        paint: impl FnOnce(Canvas<'_>, Option<u32>) -> Option<Region>,
    ) -> bool {
        let (width, height) = (self.width as usize, self.height as usize);
        let age = self.drawn.then_some(1);
        let _ = paint(Canvas::new(&mut self.pixels[..], width, height, width), age);
        self.drawn = true;
        // SAFETY: the texture and the back buffer have the same size and format, and `pixels`
        // holds `width * height` `0xAARRGGBB` pixels, which `B8G8R8A8_UNORM` reads in that
        // order, with a row pitch of `width * 4` bytes. Present waits for the next refresh.
        unsafe {
            self.context.UpdateSubresource(
                &self.texture,
                0,
                None,
                self.pixels.as_ptr().cast(),
                self.width * 4,
                0,
            );
            let Ok(back) = self.swap_chain.GetBuffer::<ID3D11Texture2D>(0) else {
                return false;
            };
            self.context.CopyResource(&back, &self.texture);
            self.swap_chain.Present(1, DXGI_PRESENT(0)).ok().is_ok()
        }
    }
}

/// The swap chain of an opaque window: a two-buffer flip model in the pixel order of the frames.
fn swap_chain_desc(width: u32, height: u32) -> DXGI_SWAP_CHAIN_DESC1 {
    DXGI_SWAP_CHAIN_DESC1 {
        Width: width,
        Height: height,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        Stereo: BOOL(0),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
        AlphaMode: DXGI_ALPHA_MODE_IGNORE,
        Flags: 0,
    }
}

/// Creates a `B8G8R8A8_UNORM` texture of `width` × `height` pixels to upload frames into.
fn create_texture(device: &ID3D11Device, width: u32, height: u32) -> Option<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: 0,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut texture: Option<ID3D11Texture2D> = None;
    // SAFETY: the descriptor is valid and the out parameter is writable.
    unsafe {
        device.CreateTexture2D(&desc, None, Some(&mut texture)).ok()?;
    }
    texture
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_presented_by_a_two_buffer_flip_model_in_bgra() {
        let desc = swap_chain_desc(800, 600);
        assert_eq!(desc.Format, DXGI_FORMAT_B8G8R8A8_UNORM);
        assert_eq!(desc.SwapEffect, DXGI_SWAP_EFFECT_FLIP_DISCARD);
        assert_eq!(desc.BufferCount, 2);
        assert_eq!(desc.AlphaMode, DXGI_ALPHA_MODE_IGNORE);
        assert_eq!((desc.Width, desc.Height), (800, 600));
    }
}
