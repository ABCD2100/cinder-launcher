//! Simplified Chinese for display strings supplied outside the shared locale catalog.
//! Keep the underlying control names, settings and driver diagnostics unchanged.

pub(super) fn active() -> bool {
    cinder_core::i18n::language() == "zh-CN"
}

pub(super) fn word<'a>(original: &'a str, chinese: &'a str) -> &'a str {
    if active() { chinese } else { original }
}

pub(super) fn language(tag: &str) -> &str {
    match cinder_core::i18n::language_tag(tag) {
        Some("en") => "英语",
        Some("de") => "德语",
        Some("es") => "西班牙语",
        Some("fr") => "法语",
        Some("it") => "意大利语",
        Some("pl") => "波兰语",
        Some("pt-BR") => "葡萄牙语（巴西）",
        Some("ru") => "俄语",
        Some("tr") => "土耳其语",
        Some("zh-TW") => "繁体中文",
        Some("zh-CN") => "简体中文",
        _ => tag,
    }
}

pub(super) fn status(mut text: String) -> String {
    if let Some((base, note)) = text.split_once("OptiScaler: ") {
        let detail = if let Some((generator, settings)) = note.strip_prefix("frames made by ")
            .and_then(|s| s.split_once(" from DLSS-G's inputs"))
        {
            let count = settings.strip_prefix(", ").and_then(|s| s.split_once("x set in "))
                .map_or(String::new(), |(n, _)| format!("（{n}×）"));
            format!("{generator} 使用 DLSS-G 输入生成帧{count}，按 Insert 查看设置。")
        } else if note.starts_with("there, no") {
            "未找到 OptiScaler.ini，按 Insert 查看帧生成设置。".to_owned()
        } else if note.contains("off in OptiScaler.ini") {
            "配置文件中已关闭帧生成。".to_owned()
        } else if note.starts_with("generates by itself") {
            let input = note.split_once("(FGInput=").and_then(|(_, s)| s.split_once(')'))
                .map_or(String::new(), |(value, _)| format!("（FGInput={value}）"));
            format!("正在独立生成帧{input}，请关闭本项。")
        } else {
            "使用 DLSS-G 输入生成帧，按 Insert 查看设置。".to_owned()
        };
        text = format!("{base}OptiScaler：{detail}");
    }
    let translated = match text.as_str() {
        "enabled (awaiting GPU probe)" => "已启用，等待检测显卡",
        "off (default)" => "关闭（默认）",
        "D3D12 GPU_UPLOAD already active (CVV not needed)" => "已启用 D3D12 GPU_UPLOAD，无需 CVV",
        "off or unavailable" => "已关闭或不可用",
        "active" => "已生效",
        "off" => "已关闭",
        "not for this game build (1.0.2.1 only)" => "仅支持游戏版本 1.0.2.1",
        "left out: the game's code is not as expected (see the log)" => "游戏代码不匹配，已跳过，详见日志",
        "on from the next start" => "下次启动时开启",
        "Streamline: not in (see the log)." => "未加载 Streamline，详见日志。",
        _ if text.starts_with("Streamline: ") => "Streamline 不可用，详见日志。",
        _ if text.starts_with("active: NVAPI CVV") => return text.replacen("active:", "已启用", 1),
        _ if text.starts_with("inactive: BAR1 only ") => return text.replace("inactive: BAR1 only ", "未启用，BAR1 仅有 ")
            .replace("(needs > 256 MiB)", "（需大于 256 MiB）"),
        _ if text.contains("不可用：") || text.starts_with("NVIDIA Image Scaling 失败：") => {
            // Driver/COM error strings have no stable vocabulary. Keep the feature and error code.
            let (feature, why) = text.split_once('：').unwrap();
            let code = why.split(|c: char| !c.is_ascii_alphanumeric()).find(|w| w.starts_with("0x"));
            return match code {
                Some(code) => format!("{feature}（{code}），详见日志。"),
                None if why.contains("尚未就绪") => text,
                None => format!("{feature}，详见日志。"),
            };
        }
        _ => {
            for (from, to) in [
                ("DLSS-G through Streamline: ", "通过 Streamline 使用 DLSS-G："),
                ("off (on at the next frame with the upscaler's inputs).", "已关闭，收到超分输入后将在下一帧开启。"),
                (" (shown ", "（实际显示 "),
                ("MFG Unlocker: external DLL active.", "已启用外部多帧生成解锁器。"),
                ("Built-in MFG Unlocker active (Ada).", "已启用内置多帧生成解锁器（Ada）。"),
                ("Built-in MFG Unlocker active.", "已启用内置多帧生成解锁器。"),
                ("Built-in MFG Unlocker active (", "已启用内置多帧生成解锁器（"),
                ("Ada gate patched, up to ", "Ada 已解锁，最高 "),
                ("Blackwell native, up to ", "Blackwell 原生支持，最高 "),
                ("RTX 30/20 requires external mfg\\winmm.dll for DLSS-G", "RTX 30/20 需使用外部 mfg\\winmm.dll 才能开启 DLSS-G"),
                ("开启 DLSS-G).", "开启 DLSS-G）。"),
                ("MFG Unlocker: Ada gate validation rejected patch (see log); held at safe cap", "多帧生成解锁器未通过 Ada 验证，维持安全上限"),
                ("MFG Unlocker: nvngx_dlssg.dll lacks multi-frame gate (update DLSS-G to 310.7+); held at 2x", "需更新 DLSS-G 至 310.7 或更高版本，当前限制为 2×"),
            ] {
                if text.contains(from) { text = text.replace(from, to); }
            }
            if let Some((asked, why)) = text.split_once("x asked, but no generated frame") {
                let note = why.split_once(").").map_or("", |(_, tail)| tail);
                return format!("{asked}×，帧生成未启动。RTX 20/30 使用多帧生成解锁器时需配合 OptiScaler（FGInput=dlssg，FGOutput=xefg），或改用 FSR 并移除解锁器。{note}");
            }
            return text.replace("x（实际显示 ", "×（实际显示 ").replace("x).", "×）。");
        }
    };
    translated.to_owned()
}

pub(super) fn control(key: &str) -> Option<(&'static str, &'static str)> {
    Some(match key {
        "move_up" => ("前进 / 加速", "步行时前进。开启键盘驾驶后可踩油门，否则使用鼠标左键。"),
        "move_down" => ("后退 / 刹车", "步行时后退。开启键盘驾驶后可刹车或倒车，否则使用鼠标右键。"),
        "move_left" => ("左移 / 左转", "步行时向左平移，驾驶时向左转向。"),
        "move_right" => ("右移 / 右转", "步行时向右平移，驾驶时向右转向。"),
        "sprint" => ("跳跃 / 确认（A）", "步行时跳跃，菜单中确认，驾驶时拉手刹。"),
        "jump" => ("近战（X）", "步行时近战攻击，或根据场景执行相应动作。"),
        "reload" => ("换弹 / 蹲下 / 返回（B）", "步行时换弹或蹲下，菜单中返回。经典键鼠布局使用 Ctrl，R 用于解谜拖动。"),
        "enter_vehicle" => ("上下车 / 抢车（Y）", "进入、抢夺或离开载具。"),
        "interact" => ("互动（方向键右）", "根据场景互动，同时发送方向键右输入。"),
        "weapon_wheel" => ("武器轮盘（LB）", "按住打开武器或物品轮盘。"),
        "cover" => ("掩护 / 切换物品栏（RB）", "步行时进入掩体，按住轮盘键时切换物品栏，驾驶时射击。"),
        "crouch" => ("冲刺 / 鸣笛（LS）", "步行时冲刺，驾驶时鸣笛。"),
        "look_behind" => ("回头看（RS）", "按下右摇杆向后看，未绑定的鼠标中键也可使用。"),
        "focus" => ("专注 / 特殊能力（LS+RS）", "按一个键同时按下左右摇杆，可绑定大写锁定键、鼠标侧键等。"),
        "menu" => ("暂停 / 菜单", "打开暂停菜单。"),
        "view" => ("镜头 / 视角", "切换镜头距离或视角模式。"),
        "dpad_up" => ("方向键上（手机）", "打开手机或在菜单中上移。"),
        "dpad_down" => ("方向键下", "切换角色或在菜单中下移。"),
        "dpad_left" => ("方向键左", "根据场景执行动作或在菜单中左移。"),
        "dpad_right" => ("方向键右", "互动或在菜单中右移。"),
        "shoot_key" => ("备用射击键（RT）", "右扳机的备用按键，鼠标左键始终可射击或加速。"),
        "aim_key" => ("备用瞄准键（LT）", "左扳机的备用按键，鼠标右键始终可瞄准或刹车。"),
        "handbrake" => ("驾驶手刹（A）", "开启键盘驾驶后可用。电影镜头中优先使用 X 自动驾驶。"),
        "right_stick_mouse" => ("鼠标控制右摇杆", "直接控制镜头时按住，可用鼠标向任意方向推动右摇杆，适用于小游戏。"),
        "walk" => ("慢走（按住）", "按住缩小左摇杆幅度，默认系数为 0.4。默认未绑定。"),
        "nitro" => ("氮气加速", "驾驶车辆或船只时按住可按下左摇杆，默认未绑定。"),
        "horn" => ("车辆鸣笛", "开启键盘驾驶后，驾驶时按住鸣笛，替代步行操作。默认未绑定。"),
        "radio_wheel" => ("电台 / 载具菜单", "开启键盘驾驶后，驾驶时控制转向灯或载具菜单，步行时打开电台。按住武器轮盘键时仍可切换面板。"),
        "headlights" => ("车灯", "开启键盘驾驶后，驾驶时切换车灯，按住可低头。默认未绑定。"),
        "left_stick_drag" => ("解谜拖动（左摇杆）", "按住并移动鼠标，松开后摇杆回中。经典键鼠布局使用鼠标侧键 4。"),
        "right_stick_drag" => ("解谜拖动（右摇杆）", "出现右摇杆图标时，按住 R 或鼠标侧键 5 并移动鼠标，松开后回中。"),
        "flight_throttle_up" => ("飞行加速 / 爬升", "仅限驾驶员。飞机加速或直升机爬升（RT），经典布局使用 W 或数字键盘加号。"),
        "flight_throttle_down" => ("飞行减速 / 下降", "仅限驾驶员。飞机刹车或倒退，直升机下降（LT），经典布局使用 S 或数字键盘减号。"),
        "flight_yaw_left" => ("向左偏航（X）", "仅限驾驶员。方向舵左转，经典布局使用 A 或数字键盘 7。"),
        "flight_yaw_right" => ("向右偏航（B）", "仅限驾驶员。方向舵右转，经典布局使用 D 或数字键盘 9。"),
        "flight_pitch_down" => ("压低机头", "仅限驾驶员。前推左摇杆，经典布局使用数字键盘 8 或 I。"),
        "flight_pitch_up" => ("抬起机头", "仅限驾驶员。后拉左摇杆起飞或爬升，经典布局使用数字键盘 5 或 K。"),
        "flight_roll_left" => ("向左滚转", "仅限驾驶员。左推左摇杆，经典布局使用数字键盘 4 或 J。"),
        "flight_roll_right" => ("向右滚转", "仅限驾驶员。右推左摇杆，经典布局使用数字键盘 6 或 L。"),
        "flight_fire" => ("飞行射击（RB）", "仅限驾驶员。使用机载武器，经典布局使用空格或数字键盘 0。"),
        "flight_gear" => ("起落架（LS）", "仅限驾驶员。按下左摇杆收放起落架，经典布局使用 G。"),
        "right_stick_up" => ("右摇杆向上", "仅键鼠模式。鼠标静止时向上推动右摇杆，可控制镜头或用于小游戏。"),
        "right_stick_down" => ("右摇杆向下", "仅键鼠模式。鼠标静止时向下推动右摇杆，可控制镜头或用于小游戏。"),
        "right_stick_left" => ("右摇杆向左", "仅键鼠模式。鼠标静止时向左推动右摇杆，可控制镜头或用于小游戏。"),
        "right_stick_right" => ("右摇杆向右", "仅键鼠模式。鼠标静止时向右推动右摇杆，可控制镜头或用于小游戏。"),
        _ => return None,
    })
}
