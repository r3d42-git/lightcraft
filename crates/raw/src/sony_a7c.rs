//! Additional embedded distortion for the measured ILCE-7C / FE 24–50 mm combination.
//! craft-raw supplies the decoded fields and their provenance for both header and full-image reads.
use crate::lens_metadata::{SonyLensStatus, SonySettingMeaning, SonySource};
use crate::{Opcode, RawImage, Rect};

const SAMPLES: usize = 1024;
const LENS: &str = "FE 24-50mm F2.8 G";

pub(super) fn apply(img: &mut RawImage) {
    if img.metadata.model.as_deref() != Some("ILCE-7C") || img.metadata.lens_model.as_deref() != Some(LENS) {
        return;
    }
    let Some(sony) = img.lens_metadata.sony.as_mut() else { return };
    let component = &mut sony.distortion;
    let g = &sony.geometry;
    let Some(table) = component.table.value.as_ref() else { return };
    // A future decoder may implement this model itself. Never add a second warp.
    if component.status != SonyLensStatus::NotValidatedModel {
        return;
    }
    component.status = if img.bits != 14
        || g.compression != 1
        || g.linear_ycbcr
        || !g.native_3_2
        || (g.storage_width, g.storage_height) != (6048, 4024)
        || g.reference != Rect::new(12, 12, 6000, 4000)
        || g.image_crop != g.reference
        || component.table.source != Some(SonySource::RawIfd)
    {
        SonyLensStatus::NotValidatedMode
    } else if !component.setting.value.is_some_and(|setting| setting.meaning == SonySettingMeaning::ForcedAuto) {
        SonyLensStatus::CameraCorrectionDisabled
    } else if table.iter().all(|v| *v == 0) {
        SonyLensStatus::Neutral
    } else if let Some(warp) = sony_jpeg_distortion(table, Rect::new(0, 0, g.storage_width, g.storage_height), g.reference) {
        img.opcodes.list3.push(warp);
        SonyLensStatus::Applied
    } else {
        SonyLensStatus::Rejected
    };
}

fn sony_jpeg_distortion(table: &[i16; 16], active: Rect, crop: Rect) -> Option<Opcode> {
    if crop != crop.clipped(active.width, active.height) || table.iter().all(|v| *v == 0) || table.iter().any(|v| !(-4096..=4096).contains(v)) {
        return None;
    }
    let (cw, ch) = (crop.width as f64, crop.height as f64);
    let spacing = cw.hypot(ch) / 30.0;
    let source = |r: f64| {
        let at = r / spacing;
        let i = (at.floor() as usize).min(14);
        let (a, b) = (f64::from(table[i]), f64::from(table[i + 1]));
        r * (1.0 + (a + (b - a) * (at - i as f64)) / 16384.0)
    };
    let border_min = cw.min(ch) / 2.0;
    let border_max = cw.hypot(ch) / 2.0;
    let border_ratio = |zoom: f64| {
        (0..=4096)
            .map(|j| {
                let r = border_min + (border_max - border_min) * j as f64 / 4096.0;
                source(r / zoom) / r
            })
            .fold(0.0, f64::max)
    };
    let (mut lo, mut hi) = (0.5, 2.0);
    if border_ratio(lo) <= 1.0 || border_ratio(hi) > 1.0 {
        return None;
    }
    for _ in 0..60 {
        let mid = (lo + hi) / 2.0;
        if border_ratio(mid) > 1.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let zoom = (lo + hi) / 2.0;
    let radius = (cw - 1.0).hypot(ch - 1.0) / 2.0;
    let basis = |r: f64| {
        let r2 = r * r;
        [r, r * r2, r * r2 * r2, r * r2 * r2 * r2]
    };
    let mut matrix = [[0.0; 4]; 4];
    let mut rhs = [0.0; 4];
    let mut previous = -1.0;
    for j in 0..=SAMPLES {
        let r = j as f64 / SAMPLES as f64;
        let mapped = source(r * radius / zoom) / radius;
        if !mapped.is_finite() || mapped <= previous {
            return None;
        }
        previous = mapped;
        let terms = basis(r);
        for (i, &a) in terms.iter().enumerate() {
            rhs[i] += a * mapped;
            for (k, &b) in terms.iter().enumerate() {
                matrix[i][k] += a * b;
            }
        }
    }
    let mut k = solve4(matrix, rhs)?;
    // Check every displayed radius, separately from the empirical camera-JPEG validation.
    for j in 0..=32768 {
        let r = j as f64 / 32768.0;
        let fit = basis(r).iter().zip(k).map(|(a, b)| a * b).sum::<f64>();
        let r2 = r * r;
        let derivative = k[0] + r2 * (3.0 * k[1] + r2 * (5.0 * k[2] + r2 * 7.0 * k[3]));
        let error_px = (fit * radius - source(r * radius / zoom)).abs() * 1440.0 / cw;
        if !error_px.is_finite() || error_px > 0.25 || derivative <= 0.0 {
            return None;
        }
    }
    let (ax, ay) = (active.width as f64 - 1.0, active.height as f64 - 1.0);
    let (cx, cy) = (crop.x as f64 + (cw - 1.0) / 2.0, crop.y as f64 + (ch - 1.0) / 2.0);
    let farthest = cx.max(ax - cx).hypot(cy.max(ay - cy));
    let ratio2 = (farthest / radius).powi(2);
    for (i, coefficient) in k.iter_mut().enumerate() {
        *coefficient *= ratio2.powi(i as i32);
    }
    Some(Opcode::WarpRectilinear { planes: vec![[k[0], k[1], k[2], k[3], 0.0, 0.0]], center: [cx / ax, cy / ay] })
}

/// Small fixed-size least-squares system; partial pivoting, no input-sized allocations.
fn solve4(mut a: [[f64; 4]; 4], mut b: [f64; 4]) -> Option<[f64; 4]> {
    for col in 0..4 {
        let pivot = (col..4).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if !a[pivot][col].is_finite() || a[pivot][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        for row in col + 1..4 {
            let factor = a[row][col] / a[col][col];
            for j in col..4 {
                a[row][j] -= factor * a[col][j];
            }
            b[row] -= factor * b[col];
        }
    }
    let mut x = [0.0; 4];
    for i in (0..4).rev() {
        x[i] = (b[i] - (i + 1..4).map(|j| a[i][j] * x[j]).sum::<f64>()) / a[i][i];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_tiff::{ByteOrder, IfdBuilder, ImageData, TiffWriter, Value, tags as t};
    const WIDE: [i16; 16] = [0, -14, -59, -130, -226, -341, -472, -615, -767, -924, -1084, -1242, -1397, -1549, -1696, -1839];

    fn file(order: ByteOrder, lens: Option<&str>, bits: u16, setting: u16, crop: [u32; 4]) -> Vec<u8> {
        let (w, h) = (6048, 4024);
        let [x, y, cw, ch] = crop;
        let mut raw = IfdBuilder::new();
        raw.set(t::MAKE, Value::Ascii("SONY".into()));
        raw.set(t::MODEL, Value::Ascii("ILCE-7C".into()));
        if let Some(lens) = lens {
            let mut exif = IfdBuilder::new();
            exif.set(t::LENS_MODEL, Value::Ascii(lens.into()));
            raw.set_child(t::EXIF_IFD, exif);
        }
        raw.set(t::IMAGE_WIDTH, Value::Long(vec![w]));
        raw.set(t::IMAGE_LENGTH, Value::Long(vec![h]));
        raw.set(t::BITS_PER_SAMPLE, Value::Short(vec![bits]));
        raw.set(t::SAMPLES_PER_PIXEL, Value::Short(vec![1]));
        raw.set(t::PHOTOMETRIC, Value::Short(vec![t::photometric::CFA]));
        raw.set(t::COMPRESSION, Value::Short(vec![1]));
        raw.set(t::WHITE_LEVEL, Value::Long(vec![16383]));
        raw.set(0x74c7, Value::Long(vec![x, y]));
        raw.set(0x74c8, Value::Long(vec![cw, ch]));
        raw.set(t::DEFAULT_CROP_ORIGIN, Value::Long(vec![x, y]));
        raw.set(t::DEFAULT_CROP_SIZE, Value::Long(vec![cw, ch]));
        raw.set(0x7036, Value::Short(vec![setting]));
        raw.set(0x7037, Value::SShort(std::iter::once(16).chain(WIDE).collect()));
        raw.set_image(ImageData::Strips { rows_per_strip: h, strips: vec![vec![0; (w * h * 2) as usize]] });
        TiffWriter::new(order, false).write(&[raw]).unwrap()
    }

    #[test]
    fn a7c_exact_lens_and_full_raw_route() {
        use SonyLensStatus::*;
        let full = [12, 12, 6000, 4000];
        for order in [ByteOrder::Little, ByteOrder::Big] {
            for (lens, bits, setting, crop, expected) in [
                (Some(LENS), 14, 17, full, Applied),
                (Some(LENS), 14, 1, full, CameraCorrectionDisabled),
                (Some(LENS), 14, 0, full, CameraCorrectionDisabled),
                (None, 14, 17, full, NotValidatedModel),
                (Some("FE 24-70mm F2.8 GM"), 14, 17, full, NotValidatedModel),
                (Some(LENS), 16, 17, full, NotValidatedMode),
                (Some(LENS), 14, 17, [12, 12, 3936, 2624], NotValidatedMode),
                (Some(LENS), 14, 17, [12, 12, 6000, 3376], NotValidatedMode),
            ] {
                let bytes = file(order, lens, bits, setting, crop);
                let info = crate::probe_info(&bytes).unwrap();
                assert_eq!(info.metadata.lens_model.as_deref(), lens);
                assert_eq!(info.lens_metadata.sony.as_ref().unwrap().distortion.status, expected);
                assert_eq!(info.opcodes.list3.len(), usize::from(expected == Applied));
                if expected == Applied {
                    assert_eq!(crate::decode(&bytes).unwrap().into_info(), info);
                }
            }
        }
    }
}
