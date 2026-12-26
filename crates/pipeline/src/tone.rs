//! CraftLibs tone maps, with R3D's generic-luminance camera looks and reference shading.
pub use craft::{CHROMA_N, GENERIC_KNEE_STOPS, GREY, LUT_MAX_EV, LUT_MIN_EV, LUT_N, ROLLOFF_STOPS};
use craft_develop::tone as craft;

/// Preserve the original smart preview keys and let CraftLibs validate the curve.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CameraTone {
    #[serde(flatten)]
    curve: craft::CameraTone,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    generic_luminance: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reference_unshaded: Option<lightcraft_develop::EmbeddedVignette>,
}

impl CameraTone {
    pub fn new(knots: [[f32; 2]; 32]) -> Option<Self> {
        Some(Self { curve: craft::CameraTone::new(knots)?, generic_luminance: false, reference_unshaded: None })
    }

    /// Carry a file-local chroma curve while retaining the exact generic RAW luminance map.
    /// The representative SDR knots remain available to consumers that inspect camera curves;
    /// rendering selects the generic process-specific LUT rather than interpolating these knots.
    pub fn generic() -> Self {
        let knots = std::array::from_fn(|i| {
            let x = GREY * 2f32.powf(-12.0 + 14.0 * i as f32 / 31.0);
            [x, generic_reference(false).apply(x)]
        });
        Self { generic_luminance: true, ..Self::new(knots).expect("fixed neutral samples form a valid tone curve") }
    }

    /// Carry the verified database shading removed from the camera reference. Rendering may then
    /// omit precisely this correction in automatic mode, retaining explicit manual amounts.
    pub fn with_reference_unshaded(self, vignette: lightcraft_develop::EmbeddedVignette) -> Self {
        Self { reference_unshaded: Some(vignette), ..self }
    }

    pub fn reference_unshaded(&self) -> Option<&lightcraft_develop::EmbeddedVignette> {
        self.reference_unshaded.as_ref()
    }

    pub fn is_generic(&self) -> bool {
        self.generic_luminance
    }

    pub fn with_chroma(self, chroma: [f32; CHROMA_N]) -> Option<Self> {
        Some(Self { curve: self.curve.with_chroma(chroma)?, ..self })
    }

    pub fn chroma(&self) -> &[f32; CHROMA_N] {
        self.curve.chroma()
    }
    pub fn knots(&self) -> &[[f32; 2]; 32] {
        self.curve.knots()
    }

    pub fn apply(&self, y: f32) -> f32 {
        if self.generic_luminance { neutral(y, false) } else { self.curve.apply(y) }
    }
    pub fn apply_rolloff(&self, y: f32) -> f32 {
        if self.generic_luminance { neutral(y, true) } else { self.curve.apply_rolloff(y) }
    }
}

fn neutral(y: f32, rolloff: bool) -> f32 {
    if y.is_finite() && y > 0.0 { generic_reference(rolloff).apply(y) } else { 0.0 }
}

// Shared neutral LUTs avoid allocating a complete generic map for every sampled pixel/DNG point.
fn generic_reference(rolloff: bool) -> &'static ToneMap {
    static CLASSIC: std::sync::OnceLock<ToneMap> = std::sync::OnceLock::new();
    static ROLLOFF: std::sync::OnceLock<ToneMap> = std::sync::OnceLock::new();
    if rolloff { ROLLOFF.get_or_init(|| ToneMap::rolloff_hdr(0.0, 0.0, 0.0, 1.0)) } else { CLASSIC.get_or_init(|| ToneMap::new(0.0, 0.0, 0.0)) }
}

/// Only the generic camera look combines a stock RAW luminance table with a
/// separate camera chroma curve. All other maps use both tables from CraftLibs.
#[derive(Clone, Debug)]
pub struct ToneMap {
    map: craft::ToneMap,
    camera_chroma: Option<[f32; CHROMA_N]>,
}

impl ToneMap {
    fn stock(map: craft::ToneMap) -> Self {
        Self { map, camera_chroma: None }
    }

    pub fn camera(curve: &CameraTone, contrast: f64, whites: f64, blacks: f64) -> Self {
        Self::camera_hdr(curve, contrast, whites, blacks, 1.0)
    }

    pub fn camera_hdr(curve: &CameraTone, contrast: f64, whites: f64, blacks: f64, peak: f32) -> Self {
        if curve.is_generic() {
            return Self { camera_chroma: Some(*curve.chroma()), ..Self::hdr(contrast, whites, blacks, peak) };
        }
        Self::stock(craft::ToneMap::camera_hdr(&curve.curve, contrast, whites, blacks, peak))
    }

    pub fn camera_rolloff_hdr(curve: &CameraTone, contrast: f64, whites: f64, blacks: f64, peak: f32) -> Self {
        if curve.is_generic() {
            return Self { camera_chroma: Some(*curve.chroma()), ..Self::rolloff_hdr(contrast, whites, blacks, peak) };
        }
        Self::stock(craft::ToneMap::camera_rolloff_hdr(&curve.curve, contrast, whites, blacks, peak))
    }

    pub fn new(contrast: f64, whites: f64, blacks: f64) -> Self {
        Self::stock(craft::ToneMap::new(contrast, whites, blacks))
    }

    pub fn hdr(contrast: f64, whites: f64, blacks: f64, peak: f32) -> Self {
        Self::stock(craft::ToneMap::hdr(contrast, whites, blacks, peak))
    }

    pub fn rolloff_hdr(contrast: f64, whites: f64, blacks: f64, peak: f32) -> Self {
        Self::stock(craft::ToneMap::rolloff_hdr(contrast, whites, blacks, peak))
    }

    pub fn display(contrast: f64, whites: f64, blacks: f64) -> Self {
        Self::stock(craft::ToneMap::display(contrast, whites, blacks))
    }

    pub fn display_hdr(contrast: f64, whites: f64, blacks: f64, peak: f32) -> Self {
        Self::stock(craft::ToneMap::display_hdr(contrast, whites, blacks, peak))
    }

    pub fn lut(&self) -> &[f32] {
        self.map.lut()
    }

    #[inline]
    pub fn apply(&self, y: f32) -> f32 {
        self.map.apply(y)
    }

    pub fn chroma_lut(&self) -> &[f32] {
        match &self.camera_chroma {
            Some(nodes) => nodes,
            None => self.map.chroma_lut(),
        }
    }

    #[inline]
    pub fn chroma_scale(&self, o: f32) -> f32 {
        let Some(nodes) = &self.camera_chroma else { return self.map.chroma_scale(o) };
        if !o.is_finite() {
            return 1.0;
        }
        let f = o.clamp(0.0, 1.0) * (CHROMA_N - 1) as f32;
        let i = (f as usize).min(CHROMA_N - 2);
        nodes[i] + (nodes[i + 1] - nodes[i]) * (f - i as f32)
    }
}

/// The default raw tone curve ([`ToneMap::new`] at neutral settings) as camera-curve knots, about 1/3 EV apart
/// from 8 EV below grey to just under display white: for a camera look that knows a photo's colour but not its tone.
pub fn default_raw_camera_tone() -> Option<CameraTone> {
    const FROM_EV: f32 = -8.0;
    const TO_EV: f32 = 2.6;
    let map = ToneMap::new(0.0, 0.0, 0.0);
    CameraTone::new(std::array::from_fn(|i| {
        let x = GREY * 2f32.powf(FROM_EV + (TO_EV - FROM_EV) * i as f32 / 31.0);
        [x, map.apply(x)]
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generic_chroma_carrier_keeps_exact_adjusted_sdr_hdr_luminance() {
        let chroma = [1.7, 1.6, 1.4, 1.3, 1.2, 1.1, 1.0, 1.0];
        let curve = CameraTone::generic().with_chroma(chroma).unwrap();
        assert!(curve.is_generic());
        let ordinary = CameraTone::new(*curve.knots()).unwrap().with_chroma(chroma).unwrap();
        let reference = ToneMap::camera(&ordinary, 0.0, 0.0, 0.0);
        let generic = ToneMap::camera(&curve, 0.0, 0.0, 0.0);
        for y in [f32::NAN, -0.5, 0.0, 0.12, 0.5, 0.99, 1.0, 1.2] {
            assert_eq!(generic.chroma_scale(y), reference.chroma_scale(y));
        }
        for (c, w, b) in [(0.0, 0.0, 0.0), (60.0, -35.0, -40.0), (-60.0, 70.0, 45.0)] {
            for peak in [1.0, 2.0, 8.0, f32::NAN] {
                for (carrier, generic) in [
                    (ToneMap::camera_hdr(&curve, c, w, b, peak), ToneMap::hdr(c, w, b, peak)),
                    (ToneMap::camera_rolloff_hdr(&curve, c, w, b, peak), ToneMap::rolloff_hdr(c, w, b, peak)),
                ] {
                    assert_eq!(carrier.lut(), generic.lut());
                    assert_eq!(carrier.chroma_lut(), &chroma);
                }
            }
            assert_eq!(ToneMap::camera(&curve, c, w, b).lut(), ToneMap::new(c, w, b).lut());
        }
        for i in 0..200 {
            let y = GREY * 2f32.powf(-16.0 + i as f32 * 0.15);
            assert_eq!(curve.apply(y), ToneMap::new(0.0, 0.0, 0.0).apply(y));
            assert_eq!(curve.apply_rolloff(y), ToneMap::rolloff_hdr(0.0, 0.0, 0.0, 1.0).apply(y));
        }
        assert!(CameraTone::new(*curve.knots()).is_some(), "representative samples remain valid camera/DNG input");
    }

    #[test]
    fn generic_chroma_marker_survives_smart_style_serde_without_changing_legacy_wire() {
        let plain = CameraTone::new(knots()).unwrap();
        let old = serde_json::json!({"knots": plain.knots(), "chroma": plain.chroma()});
        assert_eq!(serde_json::to_value(plain).unwrap(), old);
        assert!(!serde_json::from_value::<CameraTone>(old).unwrap().is_generic());
        let carrier = CameraTone::generic().with_chroma([1.5; CHROMA_N]).unwrap();
        let header = serde_json::json!({"tone": carrier});
        let decoded: CameraTone = serde_json::from_value(header["tone"].clone()).unwrap();
        assert_eq!(decoded, carrier);
        assert!(decoded.is_generic());
        assert_eq!(ToneMap::camera(&decoded, 40.0, -20.0, 35.0).lut(), ToneMap::new(40.0, -20.0, 35.0).lut());
    }

    fn knots() -> [[f32; 2]; 32] {
        std::array::from_fn(|i| {
            let x = 0.004 * 1.18f32.powi(i as i32);
            [x, 1.0 - (-2.0 * x).exp()]
        })
    }

    #[test]
    fn default_raw_camera_tone_follows_the_default_tone_curve() {
        let (camera, default) = (default_raw_camera_tone().unwrap(), ToneMap::new(0.0, 0.0, 0.0));
        for ev in [-8.0f32, -6.0, -4.0, -2.0, -1.0, 0.0, 1.0, 2.0, 2.5] {
            let y = GREY * 2f32.powf(ev);
            let (a, b) = (camera.apply(y), default.apply(y));
            assert!((a - b).abs() <= 0.01 * b.max(0.01), "{ev} EV: {a} vs {b}");
        }
    }
}
