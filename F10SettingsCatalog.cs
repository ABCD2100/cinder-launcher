using System;
using System.Collections.Generic;
using System.Globalization;

namespace CinderLauncher
{
    sealed class SettingChoice
    {
        public readonly string Value;
        readonly string displayZh;
        readonly string displayEn;

        public string Display
        {
            get { return displayEn != null ? UiLang.T(displayZh, displayEn) : UiLang.Tr(displayZh); }
        }

        public SettingChoice(string value, string display)
        {
            Value = value;
            displayZh = display ?? "";
            displayEn = null;
        }

        public SettingChoice(string value, string displayZh, string displayEn)
        {
            Value = value;
            this.displayZh = displayZh ?? "";
            this.displayEn = displayEn;
        }

        public override string ToString()
        {
            return Display;
        }
    }

    sealed class SettingDef
    {
        public readonly string Key;
        public readonly string Section;
        public readonly string Category;
        public readonly string LabelZh;
        public readonly string DescriptionZh;
        public readonly string WhenNote;
        public readonly SettingChoice[] Choices;

        public string Label { get { return UiLang.Tr(LabelZh); } }
        public string Description { get { return UiLang.Tr(DescriptionZh); } }
        public string CategoryDisplay { get { return UiLang.Tr(Category); } }
        public string WhenNoteDisplay { get { return UiLang.Tr(WhenNote); } }

        public SettingDef(string key, string section, string category, string label, string description, string whenNote, SettingChoice[] choices)
        {
            Key = key;
            Section = section;
            Category = category;
            LabelZh = label;
            DescriptionZh = description;
            WhenNote = whenNote;
            Choices = choices;
        }
    }

    sealed class ControlBindDef
    {
        public readonly string Key;
        public readonly string LabelZh;
        public readonly string DescriptionZh;
        public readonly string ModernDefault;
        public readonly string ClassicDefault;

        public string Label { get { return UiLang.Tr(LabelZh); } }
        public string Description { get { return UiLang.Tr(DescriptionZh); } }

        public ControlBindDef(string key, string label, string description, string modernDefault, string classicDefault)
        {
            Key = key;
            LabelZh = label;
            DescriptionZh = description;
            ModernDefault = modernDefault;
            ClassicDefault = classicDefault;
        }
    }

    static class F10SettingsCatalog
    {
        static SettingChoice C(string value, string display)
        {
            return new SettingChoice(value, display);
        }

        static SettingDef P(string key, string category, string label, string description, string whenNote, SettingChoice[] choices)
        {
            return new SettingDef(key, "picture", category, label, description, whenNote, choices);
        }

        static SettingDef L(string key, string category, string label, string description, string whenNote, SettingChoice[] choices)
        {
            return new SettingDef(key, "layer", category, label, description, whenNote, choices);
        }

        static SettingDef U(string key, string category, string label, string description, SettingChoice[] choices)
        {
            return new SettingDef(key, "untested", category, label, description, "立即", choices);
        }

        static SettingDef UR(string key, string category, string label, string description, SettingChoice[] choices)
        {
            return new SettingDef(key, "untested", category, label, description, "立即(重置)", choices);
        }

        static SettingDef US(string key, string category, string label, string description, SettingChoice[] choices)
        {
            return new SettingDef(key, "untested", category, label, description, "下次启动", choices);
        }

        static readonly SettingChoice[] OffOnChoices = new[]
        {
            C("default", "默认"),
            C("off", "关"),
            C("on", "开")
        };

        static readonly SettingChoice[] QualityChoices = new[]
        {
            C("default", "默认"),
            C("low", "低"),
            C("medium", "中"),
            C("high", "高"),
            C("ultra", "超高")
        };

        static readonly SettingChoice[] ZeroToThreeChoices = new[]
        {
            C("default", "默认"),
            C("0", "0"),
            C("1", "1"),
            C("2", "2"),
            C("3", "3")
        };

        static readonly SettingChoice[] Scale025To4Choices = new[]
        {
            C("default", "默认"),
            C("0.25", "0.25"),
            C("0.5", "0.5"),
            C("0.75", "0.75"),
            C("1", "1"),
            C("1.5", "1.5"),
            C("2", "2"),
            C("4", "4")
        };

        public static readonly SettingChoice[] FrameRateChoices = new[]
        {
            C("default", "默认（原版 30）"),
            C("30", "30 FPS"),
            C("40", "40 FPS"),
            C("60", "60 FPS"),
            C("120", "120 FPS"),
            C("240", "240 FPS")
        };

        static readonly SettingChoice[] FovChoices = new[]
        {
            C("default", "默认（游戏原版）"),
            C("80", "80°"),
            C("85", "85°"),
            C("90", "90°"),
            C("95", "95°"),
            C("100", "100°"),
            C("105", "105°"),
            C("110", "110°"),
            C("115", "115°"),
            C("120", "120°")
        };

        static readonly SettingChoice[] HdrPaperWhiteChoices = new[]
        {
            C("default", "默认"),
            C("80", "80 nits"),
            C("100", "100 nits"),
            C("120", "120 nits"),
            C("150", "150 nits"),
            C("203", "203 nits（推荐基准）"),
            C("250", "250 nits"),
            C("300", "300 nits"),
            C("400", "400 nits"),
            C("500", "500 nits")
        };

        static readonly SettingChoice[] HdrPeakNitsChoices = new[]
        {
            C("default", "默认（显示器上报）"),
            C("400", "400 nits"),
            C("600", "600 nits"),
            C("800", "800 nits"),
            C("1000", "1000 nits"),
            C("1500", "1500 nits"),
            C("2000", "2000 nits"),
            C("4000", "4000 nits")
        };

        // Stored in [picture], edited only on the launch page.
        public static readonly SettingDef FrameRateSetting = P("frame_rate", "启动与运行", "帧率上限",
            "单独设置基础帧率，切换画质方案时保持不变。", "立即", FrameRateChoices);

        public static readonly SettingDef[] PictureSettings = new[]
        {
            // 显示与输出
            P("language", "显示与输出", "语言",
                "F10 菜单、F9 性能面板与诊断提示的显示语言。",
                "立即", new[]
                {
                    C("default", "默认"),
                    C("zh-CN", "简体中文 (zh-CN)"),
                    C("zh-TW", "繁体中文 (zh-TW)"),
                    C("en", "English (en)"),
                    C("de", "Deutsch (de)"),
                    C("fr", "Français (fr)"),
                    C("it", "Italiano (it)"),
                    C("pl", "Polski (pl)"),
                    C("tr", "Türkçe (tr)"),
                    C("es", "Español (es)"),
                    C("pt-BR", "Português (pt-BR)"),
                    C("ru", "Русский (ru)")
                }),
            P("resolution", "显示与输出", "分辨率",
                "设置输出尺寸。内部渲染尺寸取决于超分模式。",
                "下次启动", new[]
                {
                    C("default", "默认（按主机模式）"),
                    // 16:9 (7)
                    C("3840x2160", "3840x2160 (4K · 16:9)"),
                    C("2560x1440", "2560x1440 (2K · 16:9)"),
                    C("2048x1152", "2048x1152 (16:9)"),
                    C("1920x1080", "1920x1080 (1080p · 16:9)"),
                    C("1664x936", "1664x936 (16:9)"),
                    C("1600x900", "1600x900 (16:9)"),
                    C("1280x720", "1280x720 (720p · 16:9)"),
                    // 16:10 (6)
                    C("3840x2400", "3840x2400 (16:10)"),
                    C("2880x1800", "2880x1800 (16:10)"),
                    C("2560x1600", "2560x1600 (16:10)"),
                    C("1920x1200", "1920x1200 (16:10)"),
                    C("1680x1050", "1680x1050 (16:10)"),
                    C("1280x800", "1280x800 (16:10)"),
                    // 21:9 (5)
                    C("5120x2160", "5120x2160 (21:9)"),
                    C("3840x1600", "3840x1600 (21:9)"),
                    C("3440x1440", "3440x1440 (21:9)"),
                    C("2560x1080", "2560x1080 (21:9)"),
                    C("1720x720", "1720x720 (21:9)"),
                    // 32:9 / 32:10 (3)
                    C("5120x1440", "5120x1440 (32:9)"),
                    C("3840x1200", "3840x1200 (32:10)"),
                    C("3840x1080", "3840x1080 (32:9)"),
                    // 4:3 (3)
                    C("1600x1200", "1600x1200 (4:3)"),
                    C("1440x1080", "1440x1080 (4:3)"),
                    C("1280x960", "1280x960 (4:3)")
                }),
            P("sync_interval", "显示与输出", "垂直同步间隔",
                "每帧等待屏幕刷新的次数；通常在帧率上限未固定时生效。",
                "立即(重置)", new[]
                {
                    C("default", "默认"),
                    C("1", "1"),
                    C("2", "2"),
                    C("3", "3"),
                    C("4", "4")
                }),
            P("hud_placement", "显示与输出", "HUD 位置",
                "原生超宽屏输出时的实验性雷达位置。",
                "立即", new[]
                {
                    C("default", "默认"),
                    C("centered", "居中"),
                    C("screen edges", "贴近屏幕边缘")
                }),
            P("hud_scale", "显示与输出", "HUD 缩放",
                "锚定在左下角的实验性雷达尺寸。",
                "立即", new[]
                {
                    C("default", "默认"),
                    C("50%", "50%"),
                    C("75%", "75%"),
                    C("100%", "100%"),
                    C("125%", "125%"),
                    C("150%", "150%")
                }),
            P("hdr", "显示与输出", "HDR10 输出",
                "需先在 Windows 打开 HDR。开启后 FSR 走手动路径。",
                "下次启动", OffOnChoices),
            P("hdr_paper_white", "显示与输出", "HDR 纸白亮度",
                "调整 HDR 下菜单和 HUD 的亮度，单位为尼特。",
                "立即", HdrPaperWhiteChoices),
            P("hdr_peak_nits", "显示与输出", "HDR 峰值亮度",
                "用于 HDR 色调映射。默认采用显示器上报值。",
                "下次启动", HdrPeakNitsChoices),

            // 超分与帧生成
            P("upscaler", "超分与帧生成", "超分辨率",
                "AMD Radeon 推荐 FSR。关闭后无法使用帧生成。",
                "立即(重置)", new[]
                {
                    C("default", "默认（自动）"),
                    C("off", "关闭（游戏自带）"),
                    C("fsr", "AMD FSR"),
                    C("dlss", "NVIDIA DLSS"),
                    C("dittosr", "DittoSR")
                }),
            P("upscaler_mode", "超分与帧生成", "超分模式",
                "决定内部渲染比例。比例越低，需要渲染的像素越少。",
                "立即(重置)", new[]
                {
                    C("default", "默认"),
                    C("native", "原生（1.0x）"),
                    C("ultra quality", "超高质量（0.77x）"),
                    C("quality", "质量（0.667x）"),
                    C("balanced", "平衡（0.58x）"),
                    C("performance", "性能（0.5x）"),
                    C("ultra performance", "超级性能（0.333x）")
                }),
            P("upscaler_sharpening", "超分与帧生成", "超分锐化",
                "调整超分后的锐度。过高可能加重边缘光晕。",
                "立即", new[]
                {
                    C("default", "默认（关）"),
                    C("off", "关"),
                    C("0.1", "0.1"),
                    C("0.2", "0.2"),
                    C("0.3", "0.3"),
                    C("0.4", "0.4"),
                    C("0.5", "0.5"),
                    C("0.6", "0.6"),
                    C("0.7", "0.7"),
                    C("0.8", "0.8"),
                    C("0.9", "0.9"),
                    C("1", "1.0")
                }),
            P("frame_generation", "超分与帧生成", "帧生成",
                "全部预设默认关闭插帧。FSR 超分可独立使用。",
                "立即", new[]
                {
                    C("default", "默认"),
                    C("off", "关"),
                    C("2x", "2x"),
                    C("3x", "3x"),
                    C("4x", "4x"),
                    C("5x", "5x"),
                    C("6x", "6x")
                }),
            P("frame_generator", "超分与帧生成", "帧生成器",
                "XeSS-FG 支持 8 位 SDR、2x，可搭配 FSR 超分，在游戏内按 F10 切换。",
                "立即", new[]
                {
                    C("default", "默认"),
                    C("fsr", "AMD FSR"),
                    C("mvfg", "MVFG（多倍生成）"),
                    C("dlss", "NVIDIA DLSS"),
                    C("ditto", "DittoSR"),
                    C("xess", "Intel XeSS-FG（2x）")
                }),
            P("antilag2", "超分与帧生成", "AMD Anti-Lag 2",
                "降低 AMD 显卡输入延迟。开启帧生成时可能自动停用。",
                "立即", OffOnChoices),
            P("reflex", "超分与帧生成", "NVIDIA Reflex",
                "降低输入延迟（仅限 NVIDIA 显卡，AMD 显卡保持默认即可）。",
                "立即", new[]
                {
                    C("default", "默认"),
                    C("off", "关"),
                    C("on", "开"),
                    C("boost", "增强（Boost）")
                }),

            // 画面与效果
            P("texture_detail", "画面与效果", "纹理细节",
                "降低流式纹理的级别可节省显存。高显存 AMD Radeon 卡建议保持完整。",
                "立即", new[]
                {
                    C("default", "默认（完整）"),
                    C("full", "完整"),
                    C("1 level down", "降 1 级"),
                    C("2 levels down", "降 2 级")
                }),
            P("exposure", "画面与效果", "曝光 (EV)",
                "成品画面的实时亮度 EV 偏移（-2.0 到 +2.0 EV）。",
                "立即", new[]
                {
                    C("default", "默认（0.0 EV）"),
                    C("-2.0", "-2.0 EV"),
                    C("-1.5", "-1.5 EV"),
                    C("-1.0", "-1.0 EV"),
                    C("-0.75", "-0.75 EV"),
                    C("-0.5", "-0.5 EV"),
                    C("-0.25", "-0.25 EV"),
                    C("0.0", "0.0 EV"),
                    C("+0.25", "+0.25 EV"),
                    C("+0.5", "+0.5 EV"),
                    C("+0.75", "+0.75 EV"),
                    C("+1.0", "+1.0 EV"),
                    C("+1.5", "+1.5 EV"),
                    C("+2.0", "+2.0 EV")
                }),
            P("gamma", "画面与效果", "伽马值",
                "画面伽马值，游戏默认 15 对应 2.4（gamma × 0.0533 + 1.6）。",
                "立即", new[]
                {
                    C("default", "默认（15）"),
                    C("0", "0"), C("1", "1"), C("2", "2"), C("3", "3"), C("4", "4"),
                    C("5", "5"), C("6", "6"), C("7", "7"), C("8", "8"), C("9", "9"),
                    C("10", "10"), C("11", "11"), C("12", "12"), C("13", "13"), C("14", "14"),
                    C("15", "15"), C("16", "16"), C("17", "17"), C("18", "18"), C("19", "19"),
                    C("20", "20"), C("21", "21"), C("22", "22"), C("23", "23"), C("24", "24"),
                    C("25", "25"), C("26", "26"), C("27", "27"), C("28", "28"), C("29", "29"),
                    C("30", "30")
                }),
            P("first_person", "画面与效果", "第一人称视角",
                "以角色视角观看，步行和驾驶均可；游戏中也可按 F7 切换。",
                "立即", OffOnChoices),
            P("fov_third_on_foot", "画面与效果", "FOV：第三人称步行",
                "水平视野 80°～120°（16∶9），仅适用于 1.0.2.1。",
                "立即", FovChoices),
            P("fov_third_vehicle", "画面与效果", "FOV：第三人称载具",
                "水平视野 80°～120°（16∶9），仅适用于 1.0.2.1。",
                "立即", FovChoices),
            P("fov_first_on_foot", "画面与效果", "FOV：第一人称步行",
                "水平视野 80°～120°（16∶9），仅适用于 1.0.2.1。",
                "立即", FovChoices),
            P("fov_first_vehicle", "画面与效果", "FOV：第一人称载具",
                "水平视野 80°～120°（16∶9），仅适用于 1.0.2.1。",
                "立即", FovChoices),
            P("vignette", "画面与效果", "画面暗角 (Vignette)",
                "控制画面边缘压暗效果，仅适用于 1.0.2.1。",
                "立即", OffOnChoices),
            P("film_grain", "画面与效果", "胶片颗粒 (实验)",
                "控制胶片噪点。仅适用于 1.0.2.1，效果待验证。",
                "立即", OffOnChoices),
            P("lens_flares", "画面与效果", "镜头光晕 (实验)",
                "控制强光产生的光晕。仅适用于 1.0.2.1，效果待验证。",
                "立即", OffOnChoices),
            P("scaling_mode", "画面与效果", "渲染比例 (游戏)",
                "游戏自带的渲染比例。使用 FSR 或 DLSS 时由超分接管。",
                "立即(重置)", new[]
                {
                    C("default", "默认"),
                    C("1/1", "1/1"),
                    C("1/2", "1/2"),
                    C("2/3", "2/3"),
                    C("3/4", "3/4"),
                    C("4/5", "4/5"),
                    C("5/6", "5/6"),
                    C("7/8", "7/8"),
                    C("9/10", "9/10"),
                    C("11/12", "11/12"),
                    C("14/15", "14/15"),
                    C("29/30", "29/30")
                }),
            P("taa", "画面与效果", "时间性抗锯齿 (TAA)",
                "游戏自身的时间性抗锯齿；外部超分且保持 default 时 Cinder 自动关闭原生 TAA2，显式选择 0/1/2 会优先保留该选择。需要保留默认 TAA2 时使用 CINDER_UPSCALER_KEEP_TAA=1 做 A/B。",
                "立即(重置)", new[]
                {
                    C("default", "默认"),
                    C("0", "0（关）"),
                    C("1", "1"),
                    C("2", "2")
                }),
            P("aniso", "画面与效果", "各向异性过滤",
                "仅提高非比较过滤采样器的各向异性过滤等级（比较与最小/最大归约采样器保持不变）。对新创建的采样器即时生效。",
                "立即", new[]
                {
                    C("default", "默认"),
                    C("4x", "4×"),
                    C("8x", "8×"),
                    C("16x", "16×")
                }),
            P("motion_blur", "画面与效果", "动态模糊",
                "游戏自带动态模糊开关。",
                "立即(重置)", OffOnChoices),
            P("motion_blur_limit", "画面与效果", "动态模糊上限",
                "限制动态模糊的最大长度（游戏默认 16）。",
                "立即", new[]
                {
                    C("default", "默认（16）"),
                    C("4", "4"),
                    C("8", "8"),
                    C("12", "12"),
                    C("16", "16"),
                    C("24", "24"),
                    C("32", "32")
                }),
            P("motion_blur_scale", "画面与效果", "动态模糊强度",
                "动态模糊长度乘数（游戏默认 1）。",
                "立即", new[]
                {
                    C("default", "默认（1）"),
                    C("0.25", "0.25"),
                    C("0.5", "0.5"),
                    C("0.75", "0.75"),
                    C("1", "1"),
                    C("1.5", "1.5"),
                    C("2", "2")
                }),

            // 高级与内存
            P("weather_fix", "高级与内存", "天气与季节修复 (实验)",
                "修复天气与换季。会永久写入存档，开启前请备份。",
                "下次启动", OffOnChoices),
            P("nvapi_cvv", "高级与内存", "NVAPI 显存直写 (CVV)",
                "仅适用于部分 NVIDIA 显卡；AMD 显卡保持默认即可。",
                "下次启动", OffOnChoices),
            L("keep_graphics_pipelines", "高级与内存", "常驻图形管线",
                "48 GB 建议关闭。全量常驻建议至少 64 GB 和充足提交余量。",
                "下次启动", OffOnChoices)
        };

        public static readonly string[] UntestedCategories = new[]
        {
            "全部",
            "光照与光追",
            "阴影",
            "纹理与视距",
            "水体与体积",
            "载具与人物",
            "其他与管线"
        };

        public static readonly Dictionary<string, string> RenamedSettingKeys = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
        {
            { "lod_scale", "object_detail_distance" },
            { "tex_lod_scale_global", "texture_distance_all" },
            { "tex_lod_scale_mat_high", "texture_distance_high_mat" },
            { "tex_lod_scale_mat_med", "texture_distance_medium_mat" },
            { "tex_lod_scale_mat_low", "texture_distance_low_mat" },
            { "tex_lod_scale_buildings", "texture_distance_buildings" },
            { "tex_lod_scale_objects", "texture_distance_objects" },
            { "tex_lod_scale_hd", "texture_distance_hd_models" },
            { "tex_lod_scale_orphan_hd", "texture_distance_lone_hd" },
            { "tex_lod_scale_lod", "texture_distance_distant" },
            { "tex_lod_scale_slod1", "texture_distance_far_1" },
            { "tex_lod_scale_slod2", "texture_distance_far_2" },
            { "tex_lod_scale_slod3", "texture_distance_far_3" },
            { "tex_lod_scale_slod4", "texture_distance_far_4" },
            { "max_tex_upgrades_per_frame", "texture_upgrades_a_frame" },
            { "decoration_resolution_shift", "decoration_texture_shift" },
            { "manual_mip_bias", "texture_level_bias" },
            { "ped_max_texture_quality", "people_texture_limit" },
            { "ped_prop_max_texture_quality", "people_props_texture_limit" },
            { "vehicle_max_texture_quality", "vehicle_texture_limit" },
            { "weapon_max_texture_quality", "weapon_texture_limit" }
        };

        public static string NormalizeSettingKey(string key)
        {
            if (string.IsNullOrEmpty(key)) return key;
            string mapped;
            return RenamedSettingKeys.TryGetValue(key, out mapped) ? mapped : key;
        }

        public static readonly SettingDef[] UntestedSettings = new[]
        {
            // 光照与光追 (14)
            UR("global_illumination_quality", "光照与光追", "全局光照品质", "全局光照品质。", QualityChoices),
            U("lighting_quality", "光照与光追", "光照品质", "光照品质。", QualityChoices),
            UR("reflection_quality", "光照与光追", "反射品质", "反射品质。", QualityChoices),
            UR("mirror_quality", "光照与光追", "镜面反射品质", "镜面反射品质。", QualityChoices),
            UR("subsurface_scatter_quality", "光照与光追", "次表面散射", "皮肤等材质的次表面散射品质。", QualityChoices),
            U("alpha_transmission", "光照与光追", "薄表面透光", "光线穿透树叶、布料等薄表面的品质。", QualityChoices),
            U("bvh_quality", "光照与光追", "光追结构品质", "光线追踪加速结构（BVH）的品质。", QualityChoices),
            U("rt_directional_shadows", "光照与光追", "光追太阳阴影", "太阳光线追踪阴影。", QualityChoices),
            US("rt_local_shadows", "光照与光追", "光追局部阴影", "局部光源的光线追踪阴影（rc.4 起需在渲染资源重建后生效，改为下次启动）。", QualityChoices),
            U("rt_lod_light_shadows", "光照与光追", "光追远景灯光", "远景灯光的光线追踪阴影。", OffOnChoices),
            U("rt_dynamic_shadows", "光照与光追", "光追动态阴影", "移动物体的光线追踪阴影。", OffOnChoices),
            U("ssro_sample_count", "光照与光追", "屏幕空间采样", "屏幕空间反射与遮蔽（SSRO）的采样数。", new[]
            {
                C("default", "默认"), C("1", "1"), C("2", "2"), C("4", "4"), C("8", "8")
            }),
            U("timecycle_quality", "光照与光追", "昼夜效果品质", "昼夜时间循环效果品质。", QualityChoices),
            U("lens_flares_screen_res_div_exponent", "光照与光追", "镜头光晕分辨率", "镜头光晕分辨率（按屏幕的 2 的幂次降分）。", new[]
            {
                C("default", "默认"), C("0", "0"), C("1", "1"), C("2", "2"), C("3", "3"), C("4", "4")
            }),

            // 阴影 (10)
            UR("directional_shadow_quality", "阴影", "太阳阴影品质", "太阳阴影品质。", QualityChoices),
            UR("local_shadow_quality", "阴影", "局部阴影品质", "局部光源阴影品质。", QualityChoices),
            U("directional_screen_space_shadow_quality", "阴影", "太阳屏幕阴影", "太阳屏幕空间阴影的品质。", ZeroToThreeChoices),
            U("shadow_alpha_shadow_quality", "阴影", "半透明阴影品质", "半透明表面的阴影品质。", QualityChoices),
            U("shadow_alpha_tinted_shadows", "阴影", "半透明染色阴影", "半透明表面的染色阴影。", OffOnChoices),
            U("shadow_grass_shadows", "阴影", "草地阴影", "草地阴影品质。", QualityChoices),
            U("shadow_long_shadows", "阴影", "长阴影", "长距离阴影开关。", OffOnChoices),
            U("shadow_particle_shadows", "阴影", "粒子阴影", "粒子阴影开关。", OffOnChoices),
            UR("shadow_soft_shadows", "阴影", "软阴影", "柔和阴影品质。", QualityChoices),
            U("world_height_shadow_quality", "阴影", "高度图阴影品质", "世界高度图阴影品质。", ZeroToThreeChoices),

            // 纹理与视距 (24)
            U("texture_quality", "纹理与视距", "纹理品质", "纹理品质（实验项，游戏未必读取）。", QualityChoices),
            U("texture_streaming_quality", "纹理与视距", "纹理流式加载", "纹理流式加载品质。", QualityChoices),
            U("texture_upgrades_a_frame", "纹理与视距", "每帧纹理升级数", "流式加载器每帧最多执行的纹理细节升级次数。", new[]
            {
                C("default", "默认"), C("1", "1"), C("2", "2"), C("5", "5"), C("10", "10"), C("20", "20"), C("40", "40")
            }),
            U("texture_level_bias", "纹理与视距", "纹理层级偏移", "手动纹理层级偏移（负值更锐利，正值更模糊）。", new[]
            {
                C("default", "默认"), C("-2", "-2"), C("-1", "-1"), C("-0.5", "-0.5"), C("0", "0"), C("0.5", "0.5"), C("1", "1")
            }),
            UR("decoration_texture_shift", "纹理与视距", "装饰纹理降级", "装饰纹理分辨率的 2 的幂次降级。", ZeroToThreeChoices),
            U("pom_quality", "纹理与视距", "视差遮蔽品质", "视差遮蔽贴图（POM）品质。", QualityChoices),
            U("object_detail_distance", "纹理与视距", "物体细节距离", "所有方案使用游戏默认值。手动调低后，需要靠得更近才能看到精细模型。", Scale025To4Choices),
            U("grass_lod", "纹理与视距", "草地细节距离", "所有方案使用游戏默认值。手动缩短距离可能让远处草地更稀疏。", Scale025To4Choices),
            U("small_cull_threshold", "纹理与视距", "小物体剔除阈值", "所有方案使用游戏默认值。手动调高可能让远处小物件被跳过，靠近时才出现。", new[]
            {
                C("default", "默认"), C("0", "0"), C("0.5", "0.5"), C("1", "1"), C("2", "2"), C("4", "4")
            }),
            U("imposter_quality", "纹理与视距", "远景替代体品质", "远景平面替代体（Imposter）的品质。实测单调高档不会引发整树显隐，但会额外占用约 570 MB 显存，日常建议保持默认。", QualityChoices),
            U("texture_distance_all", "纹理与视距", "纹理距离 (全部)", "所有纹理的细节距离缩放。", Scale025To4Choices),
            U("texture_distance_high_mat", "纹理与视距", "纹理距离 (高材质)", "高细节材质的纹理距离缩放。", new[]
            {
                C("default", "默认"), C("0.0625", "0.0625"), C("0.125", "0.125"), C("0.1875", "0.1875"), C("0.25", "0.25"), C("0.375", "0.375"), C("0.5", "0.5"), C("1", "1")
            }),
            U("texture_distance_medium_mat", "纹理与视距", "纹理距离 (中材质)", "中细节材质的纹理距离缩放。", new[]
            {
                C("default", "默认"), C("0.125", "0.125"), C("0.25", "0.25"), C("0.375", "0.375"), C("0.5", "0.5"), C("0.75", "0.75"), C("1", "1"), C("2", "2")
            }),
            U("texture_distance_low_mat", "纹理与视距", "纹理距离 (低材质)", "低细节材质的纹理距离缩放。", Scale025To4Choices),
            U("texture_distance_buildings", "纹理与视距", "纹理距离 (建筑)", "建筑纹理的细节距离缩放。", Scale025To4Choices),
            U("texture_distance_objects", "纹理与视距", "纹理距离 (物体)", "物体纹理的细节距离缩放。", Scale025To4Choices),
            U("texture_distance_hd_models", "纹理与视距", "纹理距离 (高清)", "高精度模型的纹理细节距离缩放。", Scale025To4Choices),
            U("texture_distance_lone_hd", "纹理与视距", "纹理距离 (独立高清)", "无父级高精度模型的纹理细节距离缩放。", Scale025To4Choices),
            U("texture_distance_distant", "纹理与视距", "纹理距离 (远景)", "远景模型的纹理细节距离缩放。", new[]
            {
                C("default", "默认"), C("0.5", "0.5"), C("1", "1"), C("1.5", "1.5"), C("2", "2"), C("3", "3"), C("4", "4"), C("8", "8")
            }),
            U("texture_distance_far_1", "纹理与视距", "纹理距离 (超远 1)", "超远景模型 1 级纹理细节距离缩放。", new[]
            {
                C("default", "默认"), C("1", "1"), C("2", "2"), C("3", "3"), C("4", "4"), C("6", "6"), C("8", "8"), C("16", "16")
            }),
            U("texture_distance_far_2", "纹理与视距", "纹理距离 (超远 2)", "超远景模型 2 级纹理细节距离缩放。", new[]
            {
                C("default", "默认"), C("2", "2"), C("4", "4"), C("6", "6"), C("8", "8"), C("12", "12"), C("16", "16"), C("32", "32")
            }),
            U("texture_distance_far_3", "纹理与视距", "纹理距离 (超远 3)", "超远景模型 3 级纹理细节距离缩放。", new[]
            {
                C("default", "默认"), C("4", "4"), C("8", "8"), C("12", "12"), C("16", "16"), C("24", "24"), C("32", "32"), C("64", "64")
            }),
            U("texture_distance_far_4", "纹理与视距", "纹理距离 (超远 4)", "超远景模型 4 级纹理细节距离缩放。", new[]
            {
                C("default", "默认"), C("8", "8"), C("16", "16"), C("24", "24"), C("32", "32"), C("48", "48"), C("64", "64"), C("128", "128")
            }),

            // 水体与体积 (13)
            U("volumetrics_quality", "水体与体积", "体积效果品质", "雾效、光束等体积效果品质。", QualityChoices),
            UR("volumetrics_lighting_quality", "水体与体积", "体积光照品质", "体积效果光照品质。", QualityChoices),
            UR("volumetrics_raymarch_resolution_unclamped", "水体与体积", "体积全分辨率", "以未限制分辨率执行体积光线步进。", OffOnChoices),
            U("water_quality", "水体与体积", "水面品质", "水面整体品质。", QualityChoices),
            UR("water_lighting_quality", "水体与体积", "水面光照品质", "水面光照品质。", QualityChoices),
            U("water_reflection_res_x", "水体与体积", "水面反射宽度", "水面反射宽度。", new[]
            {
                C("default", "默认"), C("256", "256"), C("512", "512"), C("1024", "1024"), C("2048", "2048")
            }),
            U("water_reflection_res_y", "水体与体积", "水面反射高度", "水面反射高度。", new[]
            {
                C("default", "默认"), C("128", "128"), C("256", "256"), C("512", "512"), C("1024", "1024")
            }),
            U("water_reflection_ssr", "水体与体积", "水面屏幕反射", "水面屏幕空间反射。", OffOnChoices),
            UR("water_simulation_quality", "水体与体积", "水体模拟品质", "水体模拟品质。", QualityChoices),
            U("water_surface_wave_sim_quality", "水体与体积", "水面波浪模拟", "水面波浪模拟品质。", QualityChoices),
            U("water_tessellation_quality", "水体与体积", "水面曲面细分", "水面曲面细分品质。", QualityChoices),
            UR("deepsurface_quality", "水体与体积", "深层地表品质", "雪地、泥泞、沙地变形等深层地表的品质。", QualityChoices),
            U("particle_quality", "水体与体积", "粒子品质", "粒子效果品质。", QualityChoices),

            // 载具与人物 (14)
            U("damage_models_enabled", "载具与人物", "损毁模型", "载具和物体的损毁模型开关。", OffOnChoices),
            U("decal_quality", "载具与人物", "贴花品质", "贴花品质。", QualityChoices),
            U("fur_display_quality", "载具与人物", "毛发显示品质", "毛发显示品质。", QualityChoices),
            U("hair_gpu_memory_budget", "载具与人物", "毛发显存预算", "显卡上的毛发显存预算。", QualityChoices),
            U("hair_simulation_quality", "载具与人物", "毛发模拟品质", "毛发物理模拟品质。", QualityChoices),
            U("people_texture_limit", "载具与人物", "行人纹理上限", "行人最高纹理品质。", QualityChoices),
            U("people_props_texture_limit", "载具与人物", "行人配饰纹理", "行人配饰最高纹理品质。", QualityChoices),
            U("vehicle_lod_bias", "载具与人物", "载具细节偏移", "载具细节偏移。", new[]
            {
                C("default", "默认"), C("-1", "-1"), C("-0.5", "-0.5"), C("0", "0"), C("0.5", "0.5"), C("1", "1")
            }),
            U("vehicle_texture_limit", "载具与人物", "载具纹理上限", "载具最高纹理品质。", QualityChoices),
            U("vehicle_hd_count", "载具与人物", "高精度载具数", "同时保持高精度模型的载具数量。", new[]
            {
                C("default", "默认"), C("0", "0"), C("1", "1"), C("2", "2"), C("3", "3"), C("4", "4"), C("6", "6"), C("8", "8")
            }),
            U("weapon_texture_limit", "载具与人物", "武器纹理上限", "武器最高纹理品质。", QualityChoices),
            U("tree_quality", "载具与人物", "树木品质", "近景树木品质。实测设为高/超高（High/Ultra）会单独触发中距离整树显隐，日常强烈建议保持默认（中档）。", QualityChoices),
            U("tree_tessellation_enabled", "载具与人物", "树木曲面细分", "树木曲面细分开关。", OffOnChoices),
            U("tessellation", "载具与人物", "曲面细分", "全局曲面细分级别。", QualityChoices),

            // 其他与管线 (7)
            U("desired_fps", "其他与管线", "期望帧率", "游戏在上限之外保留的目标帧率（实验项，游戏未必读取）。", new[]
            {
                C("default", "默认"), C("30", "30"), C("40", "40"), C("60", "60")
            }),
            U("graphics_quality_preset", "其他与管线", "画质预设", "游戏画质预设编号（实验项，游戏未必读取）。", ZeroToThreeChoices),
            U("async_compute_enabled", "其他与管线", "异步计算", "允许游戏在异步计算队列上执行任务（受限于 gpu_queue 设置）。", OffOnChoices),
            U("transfer_queues_enabled", "其他与管线", "传输队列", "允许游戏使用传输队列。", OffOnChoices),
            U("sharpen_intensity", "其他与管线", "锐化强度 (高级)", "高级设置中的第二锐化强度（实验项，游戏未必读取）。", new[]
            {
                C("default", "默认"), C("0", "0"), C("0.25", "0.25"), C("0.5", "0.5"), C("0.75", "0.75"), C("1", "1"), C("1.25", "1.25"), C("1.5", "1.5"), C("2", "2")
            }),
            U("map_msaa", "其他与管线", "地图抗锯齿", "地图多重采样抗锯齿。", OffOnChoices),
            U("vrs_enabled", "其他与管线", "可变速率着色 (VRS)", "可变速率着色开关。", OffOnChoices)
        };

        public static readonly SettingChoice[] ControlProfileChoices = new[]
        {
            C("modern", "现代 PC（默认）"),
            C("classic", "经典 PC（动作键位）"),
            C("custom", "自定义")
        };

        public static readonly SettingChoice[] SensitivityChoices = new[]
        {
            C("0.2", "0.20"), C("0.35", "0.35"), C("0.5", "0.50"), C("0.75", "0.75"),
            C("1.0", "1.00（默认）"), C("1.25", "1.25"), C("1.5", "1.50"), C("2.0", "2.00"),
            C("2.5", "2.50"), C("3.0", "3.00"), C("4.0", "4.00"), C("5.0", "5.00")
        };

        public static readonly SettingChoice[] AdsSensitivityChoices = new[]
        {
            C("0.25", "0.25x"), C("0.5", "0.50x"), C("0.75", "0.75x"),
            C("1.0", "1.00x（默认）"),
            C("1.25", "1.25x"), C("1.5", "1.50x"), C("2.0", "2.00x")
        };

        public static readonly SettingChoice[] BinaryZeroOneChoices = new[]
        {
            C("0", "关"),
            C("1", "开")
        };

        public static readonly SettingChoice[] AutoCenterChoices = new[]
        {
            C("1", "开（默认）"),
            C("auto", "自动"),
            C("0", "关")
        };

        public static readonly ControlBindDef[] ControlBindings = new[]
        {
            new ControlBindDef("move_up", "前进 / 油门", "步行前进，或驾驶车辆时加速。", "W", "W"),
            new ControlBindDef("move_down", "后退 / 刹车", "步行后退，或驾驶车辆时刹车/倒车。", "S", "S"),
            new ControlBindDef("move_left", "左移 / 左转", "步行左移，或驾驶车辆时左转。", "A", "A"),
            new ControlBindDef("move_right", "右移 / 右转", "步行右移，或驾驶车辆时右转。", "D", "D"),
            new ControlBindDef("sprint", "冲刺 / 手刹 (A)", "Xbox A：步行冲刺、车载手刹、菜单确认。", "SHIFT", "SPACE"),
            new ControlBindDef("jump", "跳跃 / 近战 (X)", "Xbox X：跳跃/攀爬/近战、车内切武器。", "SPACE", "B"),
            new ControlBindDef("reload", "换弹 / 返回 (B)", "Xbox B：换弹、近战/取消、菜单返回。", "R", "CTRL"),
            new ControlBindDef("enter_vehicle", "上车 / 劫车 (Y)", "Xbox Y：进入、劫持或离开载具。", "F", "F, E"),
            new ControlBindDef("interact", "交互 (十字键右)", "上下文交互动作（同时驱动十字键右）。", "E", "none"),
            new ControlBindDef("weapon_wheel", "武器轮盘 (LB)", "按住打开武器/道具轮盘。", "TAB", "TAB"),
            new ControlBindDef("cover", "掩体 / 车内开火 (RB)", "步行进掩体，车内使用武器射击。", "Q", "Q, MOUSE3"),
            new ControlBindDef("crouch", "下蹲 / 鸣笛 (LS)", "左摇杆按下：步行潜行/下蹲，车载鸣笛。", "CTRL", "SHIFT"),
            new ControlBindDef("look_behind", "向后看 (RS)", "右摇杆按下：回头看（鼠标中键也可触发）。", "C", "C"),
            new ControlBindDef("focus", "专注 / 特殊技能 (LS+RS)", "一键同时按下左右摇杆（支持 Mouse4/Mouse5 等）。", "CAPSLOCK", "CAPSLOCK"),
            new ControlBindDef("menu", "暂停菜单 (Start)", "打开游戏暂停菜单。", "ESC", "ESC"),
            new ControlBindDef("view", "视角切换 (Back)", "切换镜头远近或视角模式。", "V", "V, M"),
            new ControlBindDef("dpad_up", "十字键上 (手机)", "打开手机 / 菜单向上。", "UP", "UP, T"),
            new ControlBindDef("dpad_down", "十字键下", "切换角色 / 菜单向下。", "DOWN", "DOWN"),
            new ControlBindDef("dpad_left", "十字键左", "上下文功能 / 菜单向左。", "LEFT", "LEFT"),
            new ControlBindDef("dpad_right", "十字键右", "交互 / 菜单向右。", "RIGHT", "RIGHT"),
            new ControlBindDef("shoot_key", "射击备用键 (RT)", "右扳机键盘备用键（左键默认始终射击/加速）。", "X", "X"),
            new ControlBindDef("aim_key", "瞄准备用键 (LT)", "左扳机键盘备用键（右键默认始终瞄准/刹车）。", "Z", "Z"),
            new ControlBindDef("handbrake", "驾驶手刹 (A)", "启用键盘驾驶时的车辆手刹键。", "SPACE", "SPACE"),
            new ControlBindDef("right_stick_mouse", "鼠标模拟右摇杆", "配合直连鼠标视角用于 360 度右摇杆小游戏。", "ALT", "ALT"),
            new ControlBindDef("walk", "慢走 (按住)", "按住慢走（缩小左摇杆幅度），默认未绑定。", "none", "G"),
            new ControlBindDef("horn", "鸣笛 (车内)", "键盘驾驶时按住鸣笛（替代车内原键位）。", "none", "G"),
            new ControlBindDef("radio_wheel", "电台 / 载具菜单 (车内)", "键盘驾驶时触发十字键左。", "none", "Q"),
            new ControlBindDef("headlights", "车灯 (车内)", "键盘驾驶时切换车灯（发送 X，按住可低头）。", "none", "H"),
            new ControlBindDef("left_stick_drag", "解谜拖拽：左摇杆", "按住并移动鼠标控制左摇杆解谜。", "none", "MOUSE4"),
            new ControlBindDef("right_stick_drag", "解谜拖拽：右摇杆", "按住并移动鼠标控制右摇杆开锁/旋转解谜。", "none", "R, MOUSE5"),
            new ControlBindDef("flight_throttle_up", "飞行：加大油门 / 爬升", "仅驾驶飞机/直升机时生效。", "none", "W, NUMADD"),
            new ControlBindDef("flight_throttle_down", "飞行：减小油门 / 下降", "仅驾驶飞机/直升机时生效。", "none", "S, NUMSUBTRACT"),
            new ControlBindDef("flight_yaw_left", "飞行：左偏航 (X)", "仅驾驶飞行器时生效。", "none", "A, NUM7"),
            new ControlBindDef("flight_yaw_right", "飞行：右偏航 (B)", "仅驾驶飞行器时生效。", "none", "D, NUM9"),
            new ControlBindDef("flight_pitch_down", "飞行：机头向下俯冲", "仅驾驶飞行器时生效。", "none", "NUM8, I"),
            new ControlBindDef("flight_pitch_up", "飞行：机头向上拉起", "仅驾驶飞行器时生效。", "none", "NUM5, K"),
            new ControlBindDef("flight_roll_left", "飞行：向左滚转", "仅驾驶飞行器时生效。", "none", "NUM4, J"),
            new ControlBindDef("flight_roll_right", "飞行：向右滚转", "仅驾驶飞行器时生效。", "none", "NUM6, L"),
            new ControlBindDef("flight_fire", "飞行：武器开火 (RB)", "仅驾驶飞行器时生效。", "none", "SPACE, NUM0"),
            new ControlBindDef("flight_gear", "飞行：起落架 (L3)", "仅驾驶飞行器时生效。", "none", "G")
        };

        public static string GetControlCategory(string key)
        {
            if (string.IsNullOrEmpty(key)) return "基础与战斗";
            if (key.StartsWith("flight_", StringComparison.OrdinalIgnoreCase)) return "飞行";
            if (string.Equals(key, "enter_vehicle", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "handbrake", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "horn", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "radio_wheel", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "headlights", StringComparison.OrdinalIgnoreCase))
                return "载具";
            return "基础与战斗";
        }

        public static readonly string[] RenderPresetIds =
        {
            "1080p_perf", "1080p_quality",
            "2k_perf", "2k_quality",
            "4k_perf", "4k_quality",
            "ps5pro_experimental",
            "default"
        };

        // UI 只读取模板，应用时逐项复制。
        static readonly Dictionary<string, GraphicsPreset> Presets = new Dictionary<string, GraphicsPreset>(StringComparer.OrdinalIgnoreCase);

        public static GraphicsPreset BuildRenderPreset(string resId)
        {
            string key = resId ?? "default";
            GraphicsPreset preset;
            if (!Presets.TryGetValue(key, out preset))
            {
                preset = CreateRenderPreset(key.ToLowerInvariant());
                Presets[preset.ResId] = preset;
            }
            return preset;
        }

        // The badge is a suggestion, never a startup override. It uses VRAM, system
        // memory and CPU-thread classes so the same AMD platform guidance scales across PCs.
        public static string RecommendedPresetId(string gpu, int vramGb, int ramGb, int threads)
        {
            if (vramGb >= 20 && ramGb >= 32 && threads >= 12)
                return "4k_quality";
            if (vramGb > 0 && vramGb <= 8) return "1080p_perf";
            if ((vramGb > 0 && vramGb < 12) || (ramGb > 0 && ramGb < 24) || (threads > 0 && threads < 8))
                return "2k_perf";
            return "2k_quality";
        }

        static GraphicsPreset CreateRenderPreset(string normRes)
        {
            if (normRes == "default")
            {
                var defPic = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
                {
                    { "resolution", "default" },
                    { "upscaler", "default" },
                    { "upscaler_mode", "default" },
                    { "upscaler_sharpening", "default" },
                    { "frame_generation", "off" },
                    { "frame_generator", "default" },
                    { "antilag2", "default" },
                    { "texture_detail", "default" },
                    { "motion_blur", "default" },
                    { "vignette", "default" },
                    { "film_grain", "default" },
                    { "lens_flares", "default" },
                    { "scaling_mode", "default" },
                    { "taa", "default" },
                    { "keep_graphics_pipelines", "default" }
                };
                return new GraphicsPreset("default", "官方", "官方", "default", "原版默认", "default",
                    "恢复官方主机默认画质与全部进阶项", defPic, CreateTier("default", "default"));
            }

            switch (normRes)
            {
                case "1080p_perf":    return Render(normRes, "perf",    "1080p", "性能", "最低负载", "1920x1080", "balanced", "减轻光影与 CPU 负载");
                case "1080p_quality": return Render(normRes, "quality", "1080p", "画质", "原生清晰", "1920x1080", "native",   "原生 1080p · 动态光追阴影");
                case "2k_perf":       return Render(normRes, "perf",    "2K",    "性能", "流畅稳帧", "2560x1440", "balanced", "减轻光影与反射负载");
                case "2k_quality":    return Render(normRes, "quality", "2K",    "画质", "清晰均衡", "2560x1440", "quality",  "高光照阴影 · 动态光追阴影");
                case "4k_perf":       return Render(normRes, "perf",    "4K",    "性能", "稳帧",  "3840x2160", "balanced", "4K 稳帧 · 保留动态光追阴影");
                case "4k_quality":    return Render(normRes, "quality", "4K",    "画质", "高清甜点", "3840x2160", "quality",  "4K 高清 · 多核 CPU 城镇优化");
                case "ps5pro_experimental":
                    return Render(normRes, "ps5pro_experimental", "PS5 Pro 风格", "实验", "实验 · 未验证",
                        "3840x2160", "quality", "高质量阴影 · 反射与体积（实验）");
                default: throw new ArgumentException("未知画质方案", "normRes");
            }
        }

        static GraphicsPreset Render(string normRes, string tierId, string group, string level, string tag,
            string resolution, string upscalerMode, string use)
        {
            var pic = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
            {
                { "resolution", resolution },
                { "upscaler", "fsr" },
                { "upscaler_mode", upscalerMode },
                { "upscaler_sharpening", "default" },
                { "frame_generation", "off" },
                { "frame_generator", "default" },
                { "antilag2", "off" },
                { "texture_detail", "full" },
                { "motion_blur", "off" },
                { "vignette", "off" },
                { "scaling_mode", "default" },
                { "taa", "default" },
                { "keep_graphics_pipelines", "off" }
            };

            return new GraphicsPreset(normRes, group, level, resolution, tag, upscalerMode, use, pic, CreateTier(tierId, resolution));
        }

        static UntestedPreset CreateTier(string id, string resolution)
        {
            var unt = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            if (id == "default")
                return new UntestedPreset("清除全部进阶画质覆盖，还原游戏原版设定（保留语言、帧率上限、HDR 与视野）。", unt);

            if (id == "ps5pro_experimental")
            {
                unt["texture_streaming_quality"] = "high";
                unt["tree_tessellation_enabled"] = "off";
                unt["tessellation"] = "high";
                unt["particle_quality"] = "high";
                unt["vrs_enabled"] = "off";

                unt["global_illumination_quality"] = "high";
                unt["lighting_quality"] = "high";
                unt["directional_shadow_quality"] = "high";
                unt["local_shadow_quality"] = "medium";
                unt["shadow_soft_shadows"] = "high";
                unt["shadow_grass_shadows"] = "medium";
                unt["shadow_particle_shadows"] = "off";
                unt["shadow_long_shadows"] = "off";
                unt["rt_dynamic_shadows"] = "on";
                unt["rt_lod_light_shadows"] = "off";
                unt["rt_directional_shadows"] = "medium";
                unt["rt_local_shadows"] = "medium";
                unt["bvh_quality"] = "medium";

                unt["mirror_quality"] = "high";
                unt["reflection_quality"] = "high";
                unt["ssro_sample_count"] = "4";
                unt["water_reflection_res_x"] = "1024";
                unt["water_reflection_res_y"] = "512";
                unt["water_tessellation_quality"] = "high";

                unt["volumetrics_quality"] = "high";
                unt["volumetrics_lighting_quality"] = "medium";
                unt["volumetrics_raymarch_resolution_unclamped"] = "off";
                return new UntestedPreset(
                    "PS5 Pro 风格实验档，仅借鉴高质量主机画面取向，不代表真实 PS5 Pro 独有设置。RDNA2、RDNA3、RDNA4 尚未分别验证。",
                    unt);
            }

            // Keep default visibility, culling, tree and imposter quality across resolution presets.
            // Tune local_shadow_quality and bvh_quality to medium on multi-core friendly quality tiers
            // to avoid CPU draw-call bottlenecks in dense towns while keeping dynamic RT shadows crisp.
            bool fourK = resolution == "3840x2160";
            bool perf = id == "perf";
            if (!perf && id != "quality") throw new ArgumentException("未知进阶档位", "id");

            if (perf && !fourK)
            {
                unt["texture_streaming_quality"] = "high";
                unt["tree_tessellation_enabled"] = "off";
                unt["tessellation"] = "medium";
                unt["particle_quality"] = "low";
                unt["vrs_enabled"] = "off";

                unt["global_illumination_quality"] = "low";
                unt["lighting_quality"] = "medium";
                unt["directional_shadow_quality"] = "medium";
                unt["local_shadow_quality"] = "low";
                unt["shadow_soft_shadows"] = "low";
                unt["shadow_grass_shadows"] = "low";
                unt["shadow_particle_shadows"] = "off";
                unt["shadow_long_shadows"] = "off";
                unt["rt_dynamic_shadows"] = "off";
                unt["rt_lod_light_shadows"] = "off";
                unt["rt_directional_shadows"] = "low";
                unt["rt_local_shadows"] = "low";
                unt["bvh_quality"] = "low";

                unt["mirror_quality"] = "low";
                unt["reflection_quality"] = "low";
                unt["ssro_sample_count"] = "1";
                unt["water_reflection_res_x"] = "512";
                unt["water_reflection_res_y"] = "256";
                unt["water_tessellation_quality"] = "low";
                unt["volumetrics_quality"] = "low";
                unt["volumetrics_lighting_quality"] = "low";
                unt["volumetrics_raymarch_resolution_unclamped"] = "off";
                return new UntestedPreset("树木与远景替代体保持默认，关闭动态光追阴影并降低局部阴影/反射/体积负载，优先保证流畅度。", unt);
            }

            if (fourK)
            {
                unt["texture_streaming_quality"] = "high";
                unt["tree_tessellation_enabled"] = "off";
                unt["tessellation"] = "medium";
                unt["particle_quality"] = "medium";
                unt["vrs_enabled"] = "off";

                unt["global_illumination_quality"] = "medium";
                unt["lighting_quality"] = "medium";
                unt["directional_shadow_quality"] = perf ? "medium" : "high";
                unt["local_shadow_quality"] = "medium";
                unt["shadow_soft_shadows"] = "high";
                unt["shadow_grass_shadows"] = "low";
                unt["shadow_particle_shadows"] = "off";
                unt["shadow_long_shadows"] = "off";
                unt["rt_dynamic_shadows"] = "on";
                unt["rt_lod_light_shadows"] = "off";
                unt["rt_directional_shadows"] = "low";
                unt["rt_local_shadows"] = "low";
                unt["bvh_quality"] = "medium";

                unt["mirror_quality"] = "medium";
                unt["reflection_quality"] = "low";
                unt["ssro_sample_count"] = "2";
                unt["water_reflection_res_x"] = "512";
                unt["water_reflection_res_y"] = "256";
                unt["water_tessellation_quality"] = "medium";
                unt["volumetrics_quality"] = "medium";
                unt["volumetrics_lighting_quality"] = "low";
                unt["volumetrics_raymarch_resolution_unclamped"] = "off";

                string detail4k = perf
                    ? "FSR 平衡 (2224×1248)，树木/替代体保持默认，开启动态光追阴影与高软阴影，太阳/局部阴影与 BVH 设为中档以兼顾多核城镇稳帧。"
                    : "FSR 质量 (2560×1440)，树木/替代体保持默认，开启动态光追阴影、高太阳阴影与高软阴影，局部阴影与 BVH 设为中档减轻多核城镇绘制压力。";
                return new UntestedPreset(detail4k, unt);
            }

            // 1080p / 2K 画质档
            unt["texture_streaming_quality"] = "high";
            unt["tree_tessellation_enabled"] = "off";
            unt["tessellation"] = "high";
            unt["particle_quality"] = "high";
            unt["vrs_enabled"] = "off";

            unt["global_illumination_quality"] = "high";
            unt["lighting_quality"] = "high";
            unt["directional_shadow_quality"] = "high";
            unt["local_shadow_quality"] = "medium";
            unt["shadow_soft_shadows"] = "high";
            unt["shadow_grass_shadows"] = "medium";
            unt["shadow_particle_shadows"] = "off";
            unt["shadow_long_shadows"] = "off";
            unt["rt_dynamic_shadows"] = "on";
            unt["rt_lod_light_shadows"] = "off";
            unt["rt_directional_shadows"] = "low";
            unt["rt_local_shadows"] = "low";
            unt["bvh_quality"] = "medium";

            unt["mirror_quality"] = "high";
            unt["reflection_quality"] = "medium";
            unt["ssro_sample_count"] = "4";
            unt["water_reflection_res_x"] = "1024";
            unt["water_reflection_res_y"] = "512";
            unt["water_tessellation_quality"] = "high";
            unt["volumetrics_quality"] = "high";
            unt["volumetrics_lighting_quality"] = "medium";
            unt["volumetrics_raymarch_resolution_unclamped"] = "off";
            return new UntestedPreset("树木与远景替代体保持默认，开启高全局光照/动态光追阴影/4 次反射采样，局部阴影与 BVH 设为中档减轻 CPU 城镇压力。", unt);
        }

        public static string GetUpscalerModeLabel(string mode)
        {
            string m = (mode ?? "default").Trim().ToLowerInvariant();
            if (m == "native") return UiLang.T("原生", "Native");
            if (m == "ultra quality") return UiLang.T("超高质量", "Ultra Quality");
            if (m == "quality") return UiLang.T("质量", "Quality");
            if (m == "balanced") return UiLang.T("平衡", "Balanced");
            if (m == "performance") return UiLang.T("性能", "Performance");
            if (m == "ultra performance") return UiLang.T("超级性能", "Ultra Perf");
            return "";
        }

        public static bool TryComputeInternalRender(
            string resolution,
            string upscaler,
            string upscalerMode,
            out int outW,
            out int outH,
            out int renW,
            out int renH,
            out double scale,
            out int loadPctVs1440p)
        {
            outW = 3840;
            outH = 2160;
            bool exact = false;
            string res = (resolution ?? "").Trim().ToLowerInvariant();
            int xIdx = res.IndexOf('x');
            if (xIdx > 0)
            {
                int w, h;
                if (int.TryParse(res.Substring(0, xIdx), NumberStyles.Integer, CultureInfo.InvariantCulture, out w)
                    && int.TryParse(res.Substring(xIdx + 1), NumberStyles.Integer, CultureInfo.InvariantCulture, out h)
                    && w > 0 && h > 0)
                {
                    outW = w;
                    outH = h;
                    exact = true;
                }
            }

            string up = (upscaler ?? "default").Trim().ToLowerInvariant();
            string mode = (upscalerMode ?? "default").Trim().ToLowerInvariant();

            if (up == "off")
            {
                scale = 0.667;
            }
            else if (mode == "native") scale = 1.0;
            else if (mode == "ultra quality") scale = 0.77;
            else if (mode == "quality") scale = 2.0 / 3;
            else if (mode == "balanced") scale = 0.58;
            else if (mode == "performance") scale = 0.5;
            else if (mode == "ultra performance") scale = 1.0 / 3;
            else scale = 0.667;

            // cinder-gpu/src/dlss.rs::render_size：f32 比例，最近 16 像素网格，不超过输出边长。
            scale = (float)scale;
            renW = Math.Max(1, Math.Min(outW / 16, (int)Math.Floor(outW * scale / 16 + 0.5))) * 16;
            renH = Math.Max(1, Math.Min(outH / 16, (int)Math.Floor(outH * scale / 16 + 0.5))) * 16;
            loadPctVs1440p = (int)Math.Round((renW * (double)renH) / (2560.0 * 1440.0) * 100.0);
            return exact;
        }
    }

    sealed class GraphicsPreset
    {
        public readonly string ResId;
        readonly string detailZh;
        readonly string groupZh;
        readonly string levelZh;
        readonly string tagZh;
        readonly string summaryZh;
        readonly int internalW;
        readonly int internalH;
        public readonly string Resolution;
        public readonly string UpscalerMode;
        public readonly int LoadPercent;
        public readonly Dictionary<string, string> PictureValues;
        public readonly Dictionary<string, string> UntestedValues;

        public string Detail { get { return UiLang.Tr(detailZh); } }
        public string OutputLabel { get { return UiLang.Tr(groupZh); } }
        public string LevelLabel { get { return ResId == "default" ? UiLang.T("官方", "Stock") : UiLang.Tr(levelZh); } }
        public string Title { get { return ResId == "default" ? UiLang.T("官方默认", "Stock Default") : OutputLabel + " · " + LevelLabel; } }
        public string Tag { get { return UiLang.Tr(tagZh); } }
        public string Summary { get { return UiLang.Tr(summaryZh); } }
        public string QuickTitle
        {
            get
            {
                if (ResId == "default") return UiLang.T("官方默认", "Stock Default");
                return OutputLabel + " " + LevelLabel;
            }
        }
        public string RenderLine
        {
            get
            {
                if (ResId == "default") return UiLang.T("游戏原版默认  ·  自动输出与缩放", "Stock Title Defaults  ·  Auto Output & Scaling");
                return "FSR " + F10SettingsCatalog.GetUpscalerModeLabel(UpscalerMode)
                    + UiLang.T("  ·  内部 ", "  ·  Internal ") + internalW + "×" + internalH;
            }
        }
        public string Hint
        {
            get
            {
                if (ResId == "default")
                {
                    return UiLang.T("官方默认  ·  ", "Stock Default  ·  ") + Summary + Environment.NewLine
                        + Detail + Environment.NewLine
                        + UiLang.T("帧生成默认关闭，保存或启动后写入。", "Frame generation off by default; written on Save or Launch.");
                }
                return Title + "  ·  " + Summary + Environment.NewLine
                    + RenderLine + UiLang.Format("（相对 1440p：{0}% 像素）", " (vs 1440p: {0}% pixels)", LoadPercent) + Environment.NewLine
                    + Detail + Environment.NewLine
                    + UiLang.T("完整纹理、默认视距、无插帧。", "Full textures, stock draw distance, no frame generation.");
            }
        }

        public GraphicsPreset(
            string resId,
            string group,
            string level,
            string resolution,
            string tag,
            string upscalerMode,
            string summary,
            Dictionary<string, string> pictureValues,
            UntestedPreset tier)
        {
            ResId = resId;
            groupZh = group;
            levelZh = level;
            Resolution = resolution;
            tagZh = tag;
            UpscalerMode = upscalerMode;
            summaryZh = summary;
            PictureValues = pictureValues;
            detailZh = tier.Summary;
            UntestedValues = tier.UntestedValues;
            if (resId == "default")
            {
                LoadPercent = 100;
                return;
            }
            int outW, outH, renW, renH, percent;
            double scale;
            if (!F10SettingsCatalog.TryComputeInternalRender(resolution, "fsr", upscalerMode,
                    out outW, out outH, out renW, out renH, out scale, out percent))
                throw new ArgumentException("预设输出尺寸无效", "resolution");
            internalW = renW;
            internalH = renH;
            LoadPercent = percent;
        }

        // Apply and match the same complete set, including resets for omitted advanced values.
        public IEnumerable<KeyValuePair<string, string>> Values()
        {
            foreach (var kv in PictureValues) yield return kv;
            foreach (var def in F10SettingsCatalog.UntestedSettings)
            {
                string value;
                if (!UntestedValues.TryGetValue(def.Key, out value)) value = "default";
                yield return new KeyValuePair<string, string>(def.Key, value);
            }
        }

        public bool Matches(Func<string, string> getValue)
        {
            foreach (var kv in Values())
            {
                string cur = getValue(kv.Key);
                if (string.Equals(cur, kv.Value, StringComparison.OrdinalIgnoreCase)) continue;
                if (!string.Equals(cur, "default", StringComparison.OrdinalIgnoreCase)) return false;
                if (kv.Key == "frame_generation" && kv.Value == "off") continue;
                if (kv.Key == "keep_graphics_pipelines" && kv.Value == "off") continue;
                if (kv.Key == "texture_detail" && kv.Value == "full") continue;
                return false;
            }
            return true;
        }
    }

    sealed class UntestedPreset
    {
        public readonly string Summary;
        public readonly Dictionary<string, string> UntestedValues;

        public UntestedPreset(string summary, Dictionary<string, string> untestedValues)
        {
            Summary = summary;
            UntestedValues = untestedValues;
        }
    }
}
