//! Codecs décodés par le GPU (profils de décodage D3D11 exposés par le pilote).
//!
//! Sert à recommander, au téléchargement, le codec qui coûtera le moins de CPU une fois en fond
//! d'écran : un flux AV1 sur une carte sans décodeur AV1 serait décodé par le processeur en continu.

use std::sync::OnceLock;

use serde::Serialize;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecodeCaps {
    pub h264: bool,
    pub vp9: bool,
    /// VP9 10 bits (profil 2), utilisé par les vidéos HDR.
    pub vp9_10bit: bool,
    pub av1: bool,
    pub hevc: bool,
}

/// Détection faite une seule fois (création d'un périphérique D3D11, quelques millisecondes).
pub fn caps() -> DecodeCaps {
    static CAPS: OnceLock<DecodeCaps> = OnceLock::new();
    *CAPS.get_or_init(|| {
        let c = detect().unwrap_or_else(|e| {
            log::warn!("profils de décodage GPU indisponibles : {e}");
            DecodeCaps::default()
        });
        log::info!("décodage GPU : {c:?}");
        c
    })
}

#[cfg(windows)]
fn detect() -> windows::core::Result<DecodeCaps> {
    use windows::core::Interface;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Device, ID3D11VideoDevice, D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
        D3D11_DECODER_PROFILE_AV1_VLD_PROFILE0, D3D11_DECODER_PROFILE_H264_VLD_NOFGT, D3D11_DECODER_PROFILE_HEVC_VLD_MAIN,
        D3D11_DECODER_PROFILE_VP9_VLD_10BIT_PROFILE2, D3D11_DECODER_PROFILE_VP9_VLD_PROFILE0, D3D11_SDK_VERSION,
    };

    let mut device: Option<ID3D11Device> = None;
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    let Some(device) = device else { return Ok(DecodeCaps::default()) };
    let video: ID3D11VideoDevice = device.cast()?;
    let mut c = DecodeCaps::default();
    unsafe {
        for i in 0..video.GetVideoDecoderProfileCount() {
            let Ok(g) = video.GetVideoDecoderProfile(i) else { continue };
            if g == D3D11_DECODER_PROFILE_H264_VLD_NOFGT {
                c.h264 = true;
            } else if g == D3D11_DECODER_PROFILE_VP9_VLD_PROFILE0 {
                c.vp9 = true;
            } else if g == D3D11_DECODER_PROFILE_VP9_VLD_10BIT_PROFILE2 {
                c.vp9_10bit = true;
            } else if g == D3D11_DECODER_PROFILE_AV1_VLD_PROFILE0 {
                c.av1 = true;
            } else if g == D3D11_DECODER_PROFILE_HEVC_VLD_MAIN {
                c.hevc = true;
            }
        }
    }
    Ok(c)
}

#[cfg(not(windows))]
fn detect() -> Result<DecodeCaps, String> {
    Ok(DecodeCaps::default())
}
