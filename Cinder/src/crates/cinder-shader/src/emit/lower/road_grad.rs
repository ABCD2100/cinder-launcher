//! Experimental fine gradients for the road pixel shader. Keep opt-in until
//! headlight A/B captures on RDNA3 confirm the effect, otherwise remove it.

use crate::gfx10::Fields;
use crate::ir::Inst;
use crate::native::{HwStage, NativeProgram};

const ROAD_PS: u64 = 0xd4f7_cbbb_f181_e452;

// Byte offsets in the captured GFX10 PS. Four blended pairs, four detail
// samples and the final RG sample feed XY unpack and sqrt(max(eps, 1-x²-y²)).
// Exclude the colour reads sharing their UVs and every explicit LOD sample.
const NORMAL_XY: [usize; 13] = [
    0x15c4, 0x1624, 0x190c, 0x196c, 0x1c54, 0x1cb4, 0x1f9c, 0x1ffc, 0x4908, 0x4f54, 0x55a4,
    0x5bc0, 0x5f0c,
];

fn enabled(value: Option<&str>, rdna3: bool, wave32: bool) -> bool {
    value == Some("1") && rdna3 && wave32
}

pub(super) fn applies(native: &NativeProgram, inst: &Inst) -> bool {
    if super::super::by_hash::current_hash() != ROAD_PS
        || native.stage != HwStage::Ps
        || native.wave64
        || inst.name() != "image_sample"
        || !matches!(inst.fields, Fields::Image { dim: 1, dmask: 3, a16: false, d16: false, unorm: false, .. })
        || !NORMAL_XY.contains(&inst.machine.offset)
    {
        return false;
    }
    static REQUEST: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let value = REQUEST.get_or_init(|| std::env::var("CINDER_RDNA3_ROAD_GRAD").ok());
    // The captured pixel program is the wave32 form. Keep the workaround
    // scoped to that form even when RDNA3 reports a 64-lane device maximum.
    enabled(
        value.as_deref(),
        super::super::host_is_rdna3(),
        !native.wave64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn road_grad_target_is_the_recorded_shader_and_thirteen_rg_sites() {
        assert_eq!(ROAD_PS, 0xd4f7_cbbb_f181_e452);
        assert_eq!(NORMAL_XY.len(), 13);
        assert!(NORMAL_XY.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn road_grad_requires_exact_opt_in_and_rdna3_wave32() {
        for value in [None, Some("0"), Some("true"), Some("01"), Some("1 ")] {
            assert!(!enabled(value, true, true));
        }
        assert!(!enabled(Some("1"), false, true));
        assert!(!enabled(Some("1"), true, false));
        assert!(enabled(Some("1"), true, true));
        assert_eq!(crate::SWITCHES.iter().filter(|&&s| s == "CINDER_RDNA3_ROAD_GRAD").count(), 1);
    }
}
