//! The overlay's font: our own glyphs for the printable ASCII characters,
//! five pixels wide and nine high (seven above the baseline, two below
//! it), drawn here by hand. `#` is a pixel set; rows top to bottom, split
//! by `/`. [`glyph`] smooths them to ten by eighteen (Scale2x), which
//! rounds the diagonals.

/// Glyphs from 0x20 (space) to 0x7E (tilde).
const GLYPHS: [&str; 95] = [
    "...../...../...../...../...../...../...../...../.....", // space
    "..#../..#../..#../..#../..#../...../..#../...../.....", // !
    ".#.#./.#.#./...../...../...../...../...../...../.....", // "
    ".#.#./.#.#./#####/.#.#./#####/.#.#./.#.#./...../.....", // #
    "..#../.####/#.#../.###./..#.#/####./..#../...../.....", // $
    "##.../##..#/...#./..#../.#.../#..##/...##/...../.....", // %
    ".##../#..#./#.#../.#.../#.#.#/#..#./.##.#/...../.....", // &
    "..#../..#../...../...../...../...../...../...../.....", // '
    "...#./..#../.#.../.#.../.#.../..#../...#./...../.....", // (
    ".#.../..#../...#./...#./...#./..#../.#.../...../.....", // )
    "...../..#../#.#.#/.###./#.#.#/..#../...../...../.....", // *
    "...../..#../..#../#####/..#../..#../...../...../.....", // +
    "...../...../...../...../...../..#../..#../.#.../.....", // ,
    "...../...../...../#####/...../...../...../...../.....", // -
    "...../...../...../...../...../...../..#../...../.....", // .
    "...../....#/...#./..#../.#.../#..../...../...../.....", // /
    ".###./#...#/#..##/#.#.#/##..#/#...#/.###./...../.....", // 0
    "..#../.##../..#../..#../..#../..#../.###./...../.....", // 1
    ".###./#...#/....#/...#./..#../.#.../#####/...../.....", // 2
    "#####/...#./..#../...#./....#/#...#/.###./...../.....", // 3
    "...#./..##./.#.#./#..#./#####/...#./...#./...../.....", // 4
    "#####/#..../####./....#/....#/#...#/.###./...../.....", // 5
    "..##./.#.../#..../####./#...#/#...#/.###./...../.....", // 6
    "#####/....#/...#./..#../.#.../.#.../.#.../...../.....", // 7
    ".###./#...#/#...#/.###./#...#/#...#/.###./...../.....", // 8
    ".###./#...#/#...#/.####/....#/...#./.##../...../.....", // 9
    "...../...../..#../...../...../..#../...../...../.....", // :
    "...../...../..#../...../...../..#../.#.../...../.....", // ;
    "...#./..#../.#.../#..../.#.../..#../...#./...../.....", // <
    "...../...../#####/...../#####/...../...../...../.....", // =
    ".#.../..#../...#./....#/...#./..#../.#.../...../.....", // >
    ".###./#...#/....#/...#./..#../...../..#../...../.....", // ?
    ".###./#...#/....#/.##.#/#.#.#/#.#.#/.###./...../.....", // @
    ".###./#...#/#...#/#####/#...#/#...#/#...#/...../.....", // A
    "####./#...#/#...#/####./#...#/#...#/####./...../.....", // B
    ".###./#...#/#..../#..../#..../#...#/.###./...../.....", // C
    "###../#..#./#...#/#...#/#...#/#..#./###../...../.....", // D
    "#####/#..../#..../####./#..../#..../#####/...../.....", // E
    "#####/#..../#..../####./#..../#..../#..../...../.....", // F
    ".###./#...#/#..../#.###/#...#/#...#/.####/...../.....", // G
    "#...#/#...#/#...#/#####/#...#/#...#/#...#/...../.....", // H
    ".###./..#../..#../..#../..#../..#../.###./...../.....", // I
    "..###/...#./...#./...#./...#./#..#./.##../...../.....", // J
    "#...#/#..#./#.#../##.../#.#../#..#./#...#/...../.....", // K
    "#..../#..../#..../#..../#..../#..../#####/...../.....", // L
    "#...#/##.##/#.#.#/#.#.#/#...#/#...#/#...#/...../.....", // M
    "#...#/#...#/##..#/#.#.#/#..##/#...#/#...#/...../.....", // N
    ".###./#...#/#...#/#...#/#...#/#...#/.###./...../.....", // O
    "####./#...#/#...#/####./#..../#..../#..../...../.....", // P
    ".###./#...#/#...#/#...#/#.#.#/#..#./.##.#/...../.....", // Q
    "####./#...#/#...#/####./#.#../#..#./#...#/...../.....", // R
    ".####/#..../#..../.###./....#/....#/####./...../.....", // S
    "#####/..#../..#../..#../..#../..#../..#../...../.....", // T
    "#...#/#...#/#...#/#...#/#...#/#...#/.###./...../.....", // U
    "#...#/#...#/#...#/#...#/#...#/.#.#./..#../...../.....", // V
    "#...#/#...#/#...#/#.#.#/#.#.#/#.#.#/.#.#./...../.....", // W
    "#...#/#...#/.#.#./..#../.#.#./#...#/#...#/...../.....", // X
    "#...#/#...#/#...#/.#.#./..#../..#../..#../...../.....", // Y
    "#####/....#/...#./..#../.#.../#..../#####/...../.....", // Z
    ".###./.#.../.#.../.#.../.#.../.#.../.###./...../.....", // [
    "...../#..../.#.../..#../...#./....#/...../...../.....", // backslash
    ".###./...#./...#./...#./...#./...#./.###./...../.....", // ]
    "..#../.#.#./#...#/...../...../...../...../...../.....", // ^
    "...../...../...../...../...../...../#####/...../.....", // _
    ".#.../..#../...../...../...../...../...../...../.....", // `
    "...../...../.###./....#/.####/#...#/.####/...../.....", // a
    "#..../#..../#.##./##..#/#...#/#...#/####./...../.....", // b
    "...../...../.###./#..../#..../#...#/.###./...../.....", // c
    "....#/....#/.##.#/#..##/#...#/#...#/.####/...../.....", // d
    "...../...../.###./#...#/#####/#..../.###./...../.....", // e
    "..##./.#..#/.#.../###../.#.../.#.../.#.../...../.....", // f
    "...../...../.####/#...#/#...#/#...#/.####/....#/.###.", // g
    "#..../#..../#.##./##..#/#...#/#...#/#...#/...../.....", // h
    "..#../...../.##../..#../..#../..#../.###./...../.....", // i
    "...#./...../..##./...#./...#./...#./...#./#..#./.##..", // j
    "#..../#..../#..#./#.#../##.../#.#../#..#./...../.....", // k
    ".##../..#../..#../..#../..#../..#../.###./...../.....", // l
    "...../...../##.#./#.#.#/#.#.#/#.#.#/#.#.#/...../.....", // m
    "...../...../#.##./##..#/#...#/#...#/#...#/...../.....", // n
    "...../...../.###./#...#/#...#/#...#/.###./...../.....", // o
    "...../...../####./#...#/#...#/#...#/####./#..../#....", // p
    "...../...../.####/#...#/#...#/#...#/.####/....#/....#", // q
    "...../...../#.##./##..#/#..../#..../#..../...../.....", // r
    "...../...../.###./#..../.###./....#/####./...../.....", // s
    ".#.../.#.../###../.#.../.#.../.#..#/..##./...../.....", // t
    "...../...../#...#/#...#/#...#/#..##/.##.#/...../.....", // u
    "...../...../#...#/#...#/#...#/.#.#./..#../...../.....", // v
    "...../...../#...#/#...#/#.#.#/#.#.#/.#.#./...../.....", // w
    "...../...../#...#/.#.#./..#../.#.#./#...#/...../.....", // x
    "...../...../#...#/#...#/#...#/#...#/.####/....#/.###.", // y
    "...../...../#####/...#./..#../.#.../#####/...../.....", // z
    "...#./..#../..#../.#.../..#../..#../...#./...../.....", // {
    "..#../..#../..#../..#../..#../..#../..#../...../.....", // |
    ".#.../..#../..#../...#./..#../..#../.#.../...../.....", // }
    "...../...../.#.../#.#.#/...#./...../...../...../.....", // ~
];

/// A glyph's size before smoothing.
pub(crate) const WIDTH: usize = 5;
pub(crate) const HEIGHT: usize = 9;

/// The glyph of `c` as rows of bits (bit 4 the left column), a box for
/// what the font does not have.
fn rows(c: char) -> [u8; HEIGHT] {
    let code = c as u32;
    if !(0x20..0x7F).contains(&code) {
        return [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F, 0, 0];
    }
    let mut out = [0u8; HEIGHT];
    for (row, text) in GLYPHS[(code - 0x20) as usize]
        .split('/')
        .enumerate()
        .take(HEIGHT)
    {
        out[row] = text
            .bytes()
            .fold(0, |bits, b| (bits << 1) | u8::from(b == b'#'));
    }
    out
}

/// The glyph of `c` smoothed to twice its size: `2 * HEIGHT` rows of
/// `2 * WIDTH` pixels, true where set.
pub(crate) fn glyph(c: char) -> [[bool; 2 * WIDTH]; 2 * HEIGHT] {
    let rows = rows(c);
    let at = |x: isize, y: isize| {
        (0..WIDTH as isize).contains(&x)
            && (0..HEIGHT as isize).contains(&y)
            && rows[y as usize] >> (WIDTH as isize - 1 - x) & 1 != 0
    };
    let mut out = [[false; 2 * WIDTH]; 2 * HEIGHT];
    for y in 0..HEIGHT as isize {
        for x in 0..WIDTH as isize {
            // Scale2x: each pixel becomes four, a corner taking the colour
            // of the two neighbours beside it when those agree and the two
            // across disagree.
            let p = at(x, y);
            let (up, left, right, down) = (at(x, y - 1), at(x - 1, y), at(x + 1, y), at(x, y + 1));
            let e0 = if left == up && left != down && up != right {
                up
            } else {
                p
            };
            let e1 = if up == right && up != left && right != down {
                right
            } else {
                p
            };
            let e2 = if down == left && down != right && left != up {
                left
            } else {
                p
            };
            let e3 = if right == down && right != up && down != left {
                down
            } else {
                p
            };
            let (ox, oy) = (2 * x as usize, 2 * y as usize);
            out[oy][ox] = e0;
            out[oy][ox + 1] = e1;
            out[oy + 1][ox] = e2;
            out[oy + 1][ox + 1] = e3;
        }
    }
    out
}

/// Rasterises a non-ASCII Unicode character into a `width_px` x `height_px`
/// greyscale coverage mask (0..=255) using Windows GDI, cached per character
/// and size. Returns `None` on non-Windows targets or if GDI setup fails.
pub(super) fn rasterize_unicode(
    c: char,
    width_px: u32,
    height_px: u32,
    traditional_cjk: bool,
) -> Option<Vec<u8>> {
    #[cfg(windows)]
    {
        windows_gdi::rasterize(c, width_px, height_px, traditional_cjk)
    }
    #[cfg(not(windows))]
    {
        let _ = (c, width_px, height_px, traditional_cjk);
        None
    }
}

#[cfg(windows)]
mod windows_gdi {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::sync::{Mutex, OnceLock};

    #[repr(C)]
    struct BitmapInfoHeader {
        size: u32,
        width: i32,
        height: i32,
        planes: u16,
        bit_count: u16,
        compression: u32,
        size_image: u32,
        x_pels_per_meter: i32,
        y_pels_per_meter: i32,
        clr_used: u32,
        clr_important: u32,
    }

    #[repr(C)]
    struct BitmapInfo {
        header: BitmapInfoHeader,
        colors: [u32; 1],
    }

    #[repr(C)]
    struct GdiSize {
        cx: i32,
        cy: i32,
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
        fn DeleteDC(hdc: *mut c_void) -> i32;
        fn CreateDIBSection(
            hdc: *mut c_void,
            info: *const BitmapInfo,
            usage: u32,
            bits: *mut *mut c_void,
            section: *mut c_void,
            offset: u32,
        ) -> *mut c_void;
        fn SelectObject(hdc: *mut c_void, object: *mut c_void) -> *mut c_void;
        fn DeleteObject(object: *mut c_void) -> i32;
        #[allow(clippy::too_many_arguments)]
        fn CreateFontW(
            height: i32,
            width: i32,
            escapement: i32,
            orientation: i32,
            weight: i32,
            italic: u32,
            underline: u32,
            strikeout: u32,
            charset: u32,
            out_precision: u32,
            clip_precision: u32,
            quality: u32,
            pitch_and_family: u32,
            face: *const u16,
        ) -> *mut c_void;
        fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
        fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
        fn TextOutW(hdc: *mut c_void, x: i32, y: i32, text: *const u16, count: i32) -> i32;
        fn GetTextExtentPoint32W(hdc: *mut c_void, text: *const u16, count: i32, size: *mut GdiSize) -> i32;
        fn GetTextFaceW(hdc: *mut c_void, count: i32, face: *mut u16) -> i32;
        #[cfg(test)]
        fn GetGlyphIndicesW(dc: *mut c_void, text: *const u16, count: i32, glyphs: *mut u16, flags: u32) -> u32;
        fn GdiFlush() -> i32;
    }

    const TRANSPARENT: i32 = 1;
    const ANTIALIASED_QUALITY: u32 = 4;
    const FW_NORMAL: i32 = 400;

    fn installed(families: &[&str]) -> Vec<u16> {
        let wide = |name: &str| name.encode_utf16().chain([0]).collect::<Vec<u16>>();
        // SAFETY: self-owned DC and font objects, deleted before returning.
        let found = unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            if dc.is_null() {
                return wide(families[0]);
            }
            let found = families.iter().copied().find(|family| {
                let asked = wide(family);
                let font = CreateFontW(-16, 0, 0, 0, FW_NORMAL, 0, 0, 0, 1, 0, 0, 0, 0, asked.as_ptr());
                if font.is_null() {
                    return false;
                }
                let old = SelectObject(dc, font);
                if old.is_null() {
                    DeleteObject(font);
                    return false;
                }
                let mut got = [0u16; 64];
                let len = GetTextFaceW(dc, got.len() as i32, got.as_mut_ptr());
                SelectObject(dc, old);
                DeleteObject(font);
                let len = usize::try_from(len).unwrap_or(0).min(got.len());
                let got = String::from_utf16_lossy(&got[..len]);
                got.trim_end_matches('\0').eq_ignore_ascii_case(family)
            });
            DeleteDC(dc);
            found
        };
        wide(found.unwrap_or(families[0]))
    }

    fn face_for(c: char, traditional_cjk: bool) -> &'static [u16] {
        static LATIN: OnceLock<Vec<u16>> = OnceLock::new();
        static CJK_SC: OnceLock<Vec<u16>> = OnceLock::new();
        static CJK_TC: OnceLock<Vec<u16>> = OnceLock::new();
        if cinder_core::i18n::char_width(c) == 2 || (!traditional_cjk && super::ZH_GLYPHS.contains(c)) {
            if traditional_cjk {
                CJK_TC.get_or_init(|| installed(&["Microsoft JhengHei UI", "Microsoft JhengHei", "Microsoft YaHei UI"]))
            } else {
                CJK_SC.get_or_init(|| installed(&["Microsoft YaHei UI", "Microsoft YaHei", "Noto Sans SC", "SimHei"]))
            }
        } else {
            LATIN.get_or_init(|| installed(&["Consolas", "Segoe UI", "Tahoma"]))
        }
    }

    #[test]
    fn cinder_chinese_catalog_rasterizes_at_f9_cell_size() {
        let zh = include_str!("../../../../locales/zh-CN.json");
        for ch in [zh, include_str!("perf.rs"), include_str!("painted.rs")].into_iter()
            .flat_map(str::chars).filter(|c| !c.is_ascii())
        {
            assert!(super::ZH_GLYPHS.contains(ch), "missing {ch}");
        }
        use super::super::{GLYPH_H, Look};
        assert!(super::ZH_GLYPHS.chars().count() >= 830);
        for ch in super::ZH_GLYPHS.chars() {
            let cells = cinder_core::i18n::char_width(ch) as u32;
            let check = |w, h| {
                let mask = rasterize(ch, w, h, false).expect("GDI glyph");
                assert_eq!(mask.len(), (w * h) as usize);
                assert!(mask.iter().any(|&a| a > 0), "empty glyph {ch} at {w}x{h}");
            };
            for (cell, h) in [(8, 14), (11, 18), (15, 24), (22, 36)] {
                check(cell * cells, h);
            }
            for height in [800, 1080, 1440, 2160] {
                let look = Look::detail(Look::detail_scale((height as f32 / 1080.0).max(0.75)));
                // The two rounded cell edges can differ by one pixel depending on the column.
                let width = (cells * look.cell()) as f32 * look.scale;
                for w in [width.floor() as u32, width.ceil() as u32] {
                    check(w, look.px(GLYPH_H));
                }
            }
        }
    }

    type CacheKey = (char, u32, u32, bool);

    pub(super) fn rasterize(
        c: char,
        width_px: u32,
        height_px: u32,
        traditional_cjk: bool,
    ) -> Option<Vec<u8>> {
        if width_px == 0 || height_px == 0 {
            return None;
        }
        static CACHE: OnceLock<Mutex<HashMap<CacheKey, Vec<u8>>>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        let key = (c, width_px, height_px, traditional_cjk);
        if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return Some(hit.clone());
        }

        let face = face_for(c, traditional_cjk);
        let mut utf16 = [0u16; 2];
        let units = c.encode_utf16(&mut utf16);
        let count = units.len() as i32;

        // Font height slightly below cell height so ascenders/descenders fit cleanly.
        let font_px = ((height_px as f32 * 0.88).round() as i32).max(8);

        let info = BitmapInfo {
            header: BitmapInfoHeader {
                size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                width: width_px as i32,
                height: -(height_px as i32),
                planes: 1,
                bit_count: 32,
                compression: 0,
                size_image: 0,
                x_pels_per_meter: 0,
                y_pels_per_meter: 0,
                clr_used: 0,
                clr_important: 0,
            },
            colors: [0],
        };

        let mut alpha = Vec::new();
        // SAFETY: DC, DIB section, and font are owned by this call and released before return.
        let ok = unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            if dc.is_null() {
                return None;
            }
            let mut bits_ptr: *mut c_void = std::ptr::null_mut();
            let bmp = CreateDIBSection(dc, &info, 0, &mut bits_ptr, std::ptr::null_mut(), 0);
            if bmp.is_null() || bits_ptr.is_null() {
                if !bmp.is_null() {
                    DeleteObject(bmp);
                }
                DeleteDC(dc);
                return None;
            }
            let old_bmp = SelectObject(dc, bmp);
            let font = CreateFontW(-font_px, 0, 0, 0, FW_NORMAL, 0, 0, 0, 1, 0, 0, ANTIALIASED_QUALITY, 0, face.as_ptr());
            if font.is_null() {
                SelectObject(dc, old_bmp);
                DeleteObject(bmp);
                DeleteDC(dc);
                return None;
            }
            let old_font = SelectObject(dc, font);
            #[cfg(test)]
            if !traditional_cjk && super::ZH_GLYPHS.contains(c) {
                // A missing glyph can rasterize to a nonempty replacement box.
                let mut indices = [0xffff; 2];
                assert_eq!(GetGlyphIndicesW(dc, units.as_ptr(), count, indices.as_mut_ptr(), 1), count as u32);
                assert!(!indices[..count as usize].contains(&0xffff), "missing glyph {c} at {font_px}px");
            }

            let total = (width_px * height_px) as usize;
            std::ptr::write_bytes(bits_ptr.cast::<u32>(), 0, total);
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, 0x00FF_FFFF);

            let mut extent = GdiSize { cx: 0, cy: 0 };
            GetTextExtentPoint32W(dc, units.as_ptr(), count, &mut extent);
            let x = ((width_px as i32 - extent.cx) / 2).max(0);
            let y = ((height_px as i32 - extent.cy) / 2).max(0);
            TextOutW(dc, x, y, units.as_ptr(), count);
            GdiFlush();

            let raw = std::slice::from_raw_parts(bits_ptr.cast::<u32>(), total);
            alpha.reserve(total);
            for &pixel in raw {
                let r = (pixel >> 16) & 0xFF;
                let g = (pixel >> 8) & 0xFF;
                let b = pixel & 0xFF;
                let lum = ((r + 2 * g + b) / 4) as u8;
                alpha.push(lum);
            }

            SelectObject(dc, old_font);
            DeleteObject(font);
            SelectObject(dc, old_bmp);
            DeleteObject(bmp);
            DeleteDC(dc);
            true
        };

        if !ok {
            return None;
        }
        cache.lock().unwrap_or_else(|e| e.into_inner()).insert(key, alpha.clone());
        Some(alpha)
    }
}

/// Embedded repertoire for the Simplified Chinese overlay, including formatted
/// symbols. GDI supplies the outlines at the actual pixel size; no font file
/// is redistributed. The F10 catalog test checks both this index and GDI.
pub const ZH_GLYPHS: &str = concat!(
    "·×–—“”…→、。「」一三上下不与专且世丢两个中为主久义之乎乘也了予二于云互五交产享亮人仅仍他代令以件任份",
    "优会伟传伪估伸似伽但位低住体何余作你使例供侧便俄保修倍倒值偏停像允充先光免入全兰共关其具典兼内再写军冲决准减",
    "几出击分切列则创利别到制刷刹刺前剔力加务动包化匹区升午半单占卡即压原去参及双反发取受变叠口另只叭可台右叶号吃",
    "各合同名后向吗否启呈告员命和咔品响哒喇器噪四回因固图圆土在地场均块垂型堆填境增墨声处备复外多夜大天太失头夹夺",
    "奏奔如始子字存季它安完定实家容宽密寸对导射将小少尚尝就尺尼尽局层居屏展属峰崩巡工左差已巴布带帧常幂幅幕平并序",
    "库应底度延建开异式引张弱弹强归当录形彩影径待很得循微德志忙快忽态性总恢您意感慢戏成我或战户所手才打托扣执扩扫",
    "扬扭扳找承把投抗抢护报抬担拉拍拒拖拟拨择括拷持指按挡振捕损换据授排接控推掩描提插摇摩撤操支收改攻放效敏散数整",
    "文料断新方旁族无日旧时明易映是昼显晕景晰暂暗曝曲更替最有望期木未末本机权杆材条松板构林果枪架柄染柔查柱标栏树",
    "样根格框案桌档梅梯检棕森棵模次止正此步武殊毁每比毛气氮水永求池汽沙没油沿法泞波泥注流测浏浪海消深混添清渐渲游",
    "溃源溢滚满滤火灯灰灵点烁热然照爬父片版牙物特状狙独率玩环现珀班理琥瓶生用由电画畅界留略白的皮益盘目直相省看着",
    "瞄知短石码硬确磁示禁离种秒积称移程稍稳空穿突窄窗立端笔笛第等筑筒签简算管箭类粒精糊系素紧紫繁红约级纵纸纹线组",
    "细终经绑结绘给绝统绪维绿缓编缘缩缺罗置群翻而耗耳肤背胶能脆脑自至致航舵船色节花若英草荐获菜萄落葡蓝蔽薄藏行衡",
    "表被装西要见观规视览觉角解触言警计认让议记许论设证诊译试话询该详语说请读调谜象贝负败质贴资走起超足跃跑距跟路",
    "跳踏踩踪蹲身车转轮软轴轻载较辆辑输辨边达过运近返还这进远连迟追退送适选透递通速逻道遮避部都配酒采释重野量针钟",
    "钮链销锁锐锚键锯镜长门闪闭问闲间阈队防阳阴阶阻际降限除随隐隔雪雷雾需静非面音页项顾顿预颈频颗颜额飞饥饰饿馈马",
    "驱驶驻驾验骤高鸣黑默鼠齐齿（），：；？～",
);
