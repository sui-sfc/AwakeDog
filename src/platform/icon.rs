use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

use crate::core::coordinator::AwakeState;

/// Generates a 32x32 anti-aliased RGBA AwakeDog icon for the given state
/// using pure software rasterization and a Win32 32-bit DIB section.
pub fn create_state_icon(state: AwakeState) -> HICON {
    const SIZE: usize = 32;
    let mut pixels = vec![0u8; SIZE * SIZE * 4]; // BGRA premultiplied-friendly 32-bit

    let (badge, coat, ear_inner) = match state {
        AwakeState::PreventingSleep => (
            [22u8, 163, 74, 255],  // Emerald green
            [245u8, 184, 92, 255], // Shiba gold
            [217u8, 134, 48, 255],
        ),
        AwakeState::Idle => (
            [37u8, 99, 235, 255],  // Calm blue
            [240u8, 190, 114, 255],
            [204u8, 144, 68, 255],
        ),
        AwakeState::Disabled => (
            [100u8, 116, 139, 255], // Muted slate
            [203u8, 213, 225, 255],
            [148u8, 163, 184, 255],
        ),
    };

    let cream = [255u8, 248, 236, 255];
    let dark = [24u8, 28, 36, 255];
    let white = [255u8, 255, 255, 255];
    let amber = [250u8, 204, 21, 255];

    // 1. Outer circular badge
    fill_ellipse(&mut pixels, SIZE, 16.0, 16.0, 14.8, 14.8, badge);

    // 2. Pointed Shiba ears
    fill_triangle(
        &mut pixels,
        SIZE,
        (7.5, 14.0),
        (8.2, 5.0),
        (14.0, 9.6),
        coat,
    );
    fill_triangle(
        &mut pixels,
        SIZE,
        (24.5, 14.0),
        (23.8, 5.0),
        (18.0, 9.6),
        coat,
    );
    fill_triangle(
        &mut pixels,
        SIZE,
        (8.7, 12.2),
        (9.0, 7.1),
        (12.5, 10.0),
        ear_inner,
    );
    fill_triangle(
        &mut pixels,
        SIZE,
        (23.3, 12.2),
        (23.0, 7.1),
        (19.5, 10.0),
        ear_inner,
    );

    // 3. Head and cream cheeks/muzzle
    fill_ellipse(&mut pixels, SIZE, 16.0, 17.0, 9.6, 8.6, coat);
    fill_ellipse(&mut pixels, SIZE, 16.0, 20.2, 7.0, 4.8, cream);

    // 4. Eyes
    if state == AwakeState::Disabled {
        // Closed sleeping eyes (short horizontal strokes)
        fill_ellipse(&mut pixels, SIZE, 12.2, 15.8, 2.1, 0.7, dark);
        fill_ellipse(&mut pixels, SIZE, 19.8, 15.8, 2.1, 0.7, dark);
    } else {
        let r = if state == AwakeState::PreventingSleep {
            1.95
        } else {
            1.65
        };
        fill_ellipse(&mut pixels, SIZE, 12.2, 15.4, r, r, dark);
        fill_ellipse(&mut pixels, SIZE, 19.8, 15.4, r, r, dark);
        if state == AwakeState::PreventingSleep {
            fill_ellipse(&mut pixels, SIZE, 11.6, 14.8, 0.65, 0.65, white);
            fill_ellipse(&mut pixels, SIZE, 19.2, 14.8, 0.65, 0.65, white);
        }
    }

    // 5. Nose
    fill_ellipse(&mut pixels, SIZE, 16.0, 19.2, 1.9, 1.4, dark);

    // 6. Active amber status dot when preventing sleep
    if state == AwakeState::PreventingSleep {
        fill_ellipse(&mut pixels, SIZE, 25.5, 25.5, 4.6, 4.6, white);
        fill_ellipse(&mut pixels, SIZE, 25.5, 25.5, 3.2, 3.2, amber);
    }

    create_hicon_from_rgba(&pixels, SIZE as i32)
}

fn blend_pixel(buf: &mut [u8], size: usize, x: usize, y: usize, rgba: [u8; 4], coverage: f32) {
    let alpha = (rgba[3] as f32 / 255.0) * coverage.clamp(0.0, 1.0);
    if alpha <= 0.001 {
        return;
    }

    let idx = (y * size + x) * 4;
    let dst_b = buf[idx] as f32 / 255.0;
    let dst_g = buf[idx + 1] as f32 / 255.0;
    let dst_r = buf[idx + 2] as f32 / 255.0;
    let dst_a = buf[idx + 3] as f32 / 255.0;

    let src_r = rgba[0] as f32 / 255.0;
    let src_g = rgba[1] as f32 / 255.0;
    let src_b = rgba[2] as f32 / 255.0;

    let out_a = alpha + dst_a * (1.0 - alpha);
    if out_a <= 0.001 {
        return;
    }

    let out_r = (src_r * alpha + dst_r * dst_a * (1.0 - alpha)) / out_a;
    let out_g = (src_g * alpha + dst_g * dst_a * (1.0 - alpha)) / out_a;
    let out_b = (src_b * alpha + dst_b * dst_a * (1.0 - alpha)) / out_a;

    buf[idx] = (out_b * 255.0).round().clamp(0.0, 255.0) as u8;
    buf[idx + 1] = (out_g * 255.0).round().clamp(0.0, 255.0) as u8;
    buf[idx + 2] = (out_r * 255.0).round().clamp(0.0, 255.0) as u8;
    buf[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn fill_ellipse(buf: &mut [u8], size: usize, cx: f32, cy: f32, rx: f32, ry: f32, rgba: [u8; 4]) {
    let min_x = ((cx - rx - 1.5).floor().max(0.0)) as usize;
    let max_x = ((cx + rx + 1.5).ceil().min((size - 1) as f32)) as usize;
    let min_y = ((cy - ry - 1.5).floor().max(0.0)) as usize;
    let max_y = ((cy + ry + 1.5).ceil().min((size - 1) as f32)) as usize;

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let mut hits = 0u32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let px = x as f32 + (sx as f32 + 0.5) * 0.25;
                    let py = y as f32 + (sy as f32 + 0.5) * 0.25;
                    let dx = (px - cx) / rx;
                    let dy = (py - cy) / ry;
                    if dx * dx + dy * dy <= 1.0 {
                        hits += 1;
                    }
                }
            }
            if hits > 0 {
                blend_pixel(buf, size, x, y, rgba, hits as f32 / 16.0);
            }
        }
    }
}

fn fill_triangle(
    buf: &mut [u8],
    size: usize,
    a: (f32, f32),
    b: (f32, f32),
    c: (f32, f32),
    rgba: [u8; 4],
) {
    let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as usize;
    let max_x = a.0.max(b.0).max(c.0).ceil().min((size - 1) as f32) as usize;
    let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as usize;
    let max_y = a.1.max(b.1).max(c.1).ceil().min((size - 1) as f32) as usize;

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let mut hits = 0u32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let p = (x as f32 + (sx as f32 + 0.5) * 0.25, y as f32 + (sy as f32 + 0.5) * 0.25);
                    if point_in_triangle(p, a, b, c) {
                        hits += 1;
                    }
                }
            }
            if hits > 0 {
                blend_pixel(buf, size, x, y, rgba, hits as f32 / 16.0);
            }
        }
    }
}

fn edge(a: (f32, f32), b: (f32, f32), p: (f32, f32)) -> f32 {
    (p.0 - a.0) * (b.1 - a.1) - (p.1 - a.1) * (b.0 - a.0)
}

fn point_in_triangle(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let e1 = edge(a, b, p);
    let e2 = edge(b, c, p);
    let e3 = edge(c, a, p);
    let has_neg = e1 < 0.0 || e2 < 0.0 || e3 < 0.0;
    let has_pos = e1 > 0.0 || e2 > 0.0 || e3 > 0.0;
    !(has_neg && has_pos)
}

fn create_hicon_from_rgba(bgra_pixels: &[u8], size: i32) -> HICON {
    unsafe {
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = size;
        bi.bmiHeader.biHeight = -size; // Top-down DIB
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut c_void = null_mut();
        let hbm_color = CreateDIBSection(null_mut(), &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if hbm_color.is_null() || bits.is_null() {
            return null_mut();
        }

        std::ptr::copy_nonoverlapping(bgra_pixels.as_ptr(), bits as *mut u8, bgra_pixels.len());

        let hbm_mask = CreateBitmap(size, size, 1, 1, null());
        let icon_info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };

        let hicon = CreateIconIndirect(&icon_info);
        DeleteObject(hbm_color as _);
        if !hbm_mask.is_null() {
            DeleteObject(hbm_mask as _);
        }
        hicon
    }
}
