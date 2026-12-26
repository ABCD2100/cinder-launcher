// Compiled with the three launcher sources and an explicit test entry point.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Text;
using System.Threading;
using System.Windows.Forms;

namespace CinderLauncher
{
    static class Wave6Tests
    {
        const BindingFlags Flags = BindingFlags.NonPublic | BindingFlags.Public | BindingFlags.Instance | BindingFlags.Static;
        static MainWindow window;
        static int checks;

        static object Call(string name, params object[] args)
        {
            try { return typeof(MainWindow).GetMethod(name, Flags).Invoke(window, args); }
            catch (TargetInvocationException e) { throw e.InnerException; }
        }

        static T Field<T>(string name)
        {
            return (T)typeof(MainWindow).GetField(name, Flags).GetValue(window);
        }

        static void Check(bool condition, string name)
        {
            if (!condition) throw new Exception(name);
            checks++;
        }

        static void Import(params string[] lines)
        {
            Call("ImportSettingsLines", (object)lines);
        }

        static Dictionary<string, string> Options()
        {
            return (Dictionary<string, string>)Call("ReadOptionControls");
        }

        static IEnumerable<Control> Children(Control parent)
        {
            foreach (Control c in parent.Controls)
            {
                yield return c;
                foreach (Control child in Children(c)) yield return child;
            }
        }

        static void CheckObservedDefaults(string root)
        {
            string logs = Path.Combine(root, "sample-logs");
            string sessions = Path.Combine(logs, "sessions");
            Directory.CreateDirectory(sessions);
            const string build = "build          Xbox Series master (b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93)\n";
            const string console = "console        Xbox Series S\n";
            const string ps5 = "console preset ps5 (presets.zmt key 0xcafed00d)\n";
            const string own = "settings       the title's own values: lighting_quality=";
            Func<string, Dictionary<string, string>> read = profile =>
                (Dictionary<string, string>)Call("ReadObservedDefaults", logs, profile);
            File.WriteAllText(Path.Combine(logs, "play.log"), "build          other\n" + console + ps5 + own + "low\n");
            File.WriteAllText(Path.Combine(sessions, "play-3.log"), build + console + ps5 + "settings       overrides: lighting_quality=low\n");
            Check(read("ps5").Count == 0, "reject other build and user overrides");
            File.WriteAllText(Path.Combine(sessions, "play-2.log"), build + console + ps5 + own + "high, gamma=15\n");
            File.WriteAllText(Path.Combine(sessions, "play-1.log"), build + console + own + "medium\n");
            Check(read("ps5")["lighting_quality"] == "high" && read("ps5")["gamma"] == "15", "observed forced preset");
            Check(read("series-s")["lighting_quality"] == "medium", "exclude forced preset from Series S");
        }

        static void CheckGraphicsAdvice(string root)
        {
            var start = Options();
            var choices = new Dictionary<string,string> { { "gpu_pools","auto" }, { "rt_reflections","off" },
                { "rt_lighting","off" }, { "rt_shadows","off" }, { "sun_atlas","on" } };
            var defs = Field<Dictionary<string,SettingDef>>("AllSettingDefs");
            Check(defs.Values.Count(d => d.Section == "untested") == 89, "advanced catalog");
            foreach (var pair in choices)
            {
                Check(start[pair.Key] == (pair.Key.StartsWith("rt_") ? "default" : "off"), "opt-in startup " + pair.Key);
                Check(!(bool)Call("IsValidOptionValue", pair.Key, "none"), "invalid " + pair.Key);
                Call("ApplyOptionValues", new Dictionary<string,string> { { pair.Key, pair.Value } }, false);
                Check(Options()[pair.Key] == pair.Value, "switch " + pair.Key);
                Call("ApplyOptionValues", start, false);
                Check(Options()[pair.Key] == start[pair.Key], "restore " + pair.Key);
            }
            foreach (var key in new[] { "sharpen_enabled","terrain_quality","terrain_shadow_quality","particle_lighting_quality",
                "hair_quality","scattering_volume_quality","volumetrics_raymarch_quality","ambient_lighting_quality" })
                foreach (var profile in new[] { "series-s","series-x","ps5","ps5-pro" })
                    Check(defs[key].Choices.Any(c => c.Value == NativePictureDefaults.Lookup(profile,key)), profile+" "+key);
            Check(((string)Call("GraphicsRisk", "rt_local_shadows", "high")).Length > 0, "4K RT risk");
            Check(((string)Call("GraphicsRisk", "rt_local_shadows", "medium")).Length == 0, "medium RT");
            Check(((string)Call("GraphicsRisk", "global_illumination_quality", "ultra")).Length > 0, "GI risk");
            string log = Path.Combine(root,"budget.log");
            File.WriteAllLines(log, new[] { "host device: selected high-performance adapter \u001b[3madapter\u001b[0m=\u001b[0mExample GPU vendor=0x1",
                "the card's own in use 513 MB of a budget of 16000 MB", "the card's own in use 600 MB of a budget of 15600 MB" });
            Check(GraphicsAdvice.RecentBudget(log,"Example GPU") == 15600 && GraphicsAdvice.RecentBudget(log,"Other") == 0,"budget and adapter");
            foreach (int gb in new[] { 0,4,8,12,16,20,24 })
                for (int level = -1; level <= 10; level++)
                {
                    var plan = GraphicsAdvice.Build(gb,0,12,8294400,3686400,false,false,level);
                    Check(plan.Changes.All(p => defs[p.Key].Choices.Any(c => c.Value == p.Value)), "legal tier values " + level);
                    Check(plan.Changes["rt_local_shadows"] != "high" && plan.Changes["volumetrics_raymarch_resolution_unclamped"] == "off", "limits");
                    Check(!plan.Changes.ContainsKey("resolution") && !plan.Changes.ContainsKey("frame_generation") &&
                        !plan.Changes.ContainsKey("upscaler_mode") && !plan.Changes.ContainsKey("language"), "independent core");
                }
            var normal = GraphicsAdvice.Build(20,16400,12,8294400,3686400,false,false,-1);
            var stressed = GraphicsAdvice.Build(20,9000,12,8294400,8294400,true,true,-1);
            Check(normal.Recommended > stressed.Recommended && stressed.Available == 4392, "adaptive recommendation");
            Check(!(bool)Call("AdviceChanges", "texture_detail", "full"), "keep equivalent inherited texture detail");
            string old = (string)Call("GetSettingValue", "reflection_quality");
            Call("ApplyGraphicsAdvice",normal);
            Check((string)Call("GetSettingValue", "reflection_quality") == normal.Changes["reflection_quality"], "apply plan");
            Call("UndoLastPreset");
            Check((string)Call("GetSettingValue", "reflection_quality") == old, "undo plan");
        }

        static void CheckDefaultLabels()
        {
            var mode = Field<DarkComboBox>("mode");
            var profile = Field<DarkComboBox>("consolePreset");
            var combos = Field<Dictionary<string, DarkComboBox>>("settingCombos");
            var list = Field<UntestedListView>("untestedListView");
            var label = typeof(UntestedListView).GetMethod("GetDisplayLabel", Flags);
            Func<string, string, string> advanced = (key, value) => (string)label.Invoke(list,
                new object[] { F10SettingsCatalog.UntestedSettings.Single(d => d.Key == key), value });
            Func<string, string> picture = key => combos[key].Items.Cast<SettingChoice>().Single(c => c.Value == "default").Display;
            int savedMode = mode.SelectedIndex;
            string savedProfile = Options()["console_preset"];
            string savedUpscaler = (string)Call("GetSettingValue", "upscaler");
            mode.SelectedIndex = 1;
            Call("SetComboByValue", profile, "default");
            foreach (bool en in new[] { false, true })
            {
                Call("SwitchUiLanguage", en, false);
                foreach (string name in new[] { "series-x", "ps5-pro" })
                {
                    Call("SetComboByValue", profile, name);
                    bool pro = name == "ps5-pro";
                    foreach (var def in F10SettingsCatalog.PictureSettings.Concat(F10SettingsCatalog.UntestedSettings))
                    {
                        string text = def.Section == "untested" ? advanced(def.Key, "default") : picture(def.Key);
                        Check(text.StartsWith(en ? "Default (" : "默认（") && text.EndsWith(en ? ")" : "）")
                            && !text.Contains("未记录") && !text.Contains("not recorded"), name + " " + def.Key + " " + text);
                    }
                    Check(advanced("global_illumination_quality", "default") == (en
                        ? (pro ? "Default (High)" : "Default (Medium)") : (pro ? "默认（高）" : "默认（中）")), "GI tier");
                    Check(picture("motion_blur_scale") == UiLang.Format("默认（{0}）", "Default ({0})", pro ? "1.5" : "1"), "blur scale");
                    Check(advanced("water_quality", "default") == UiLang.T("默认（自定义）", "Default (Custom)"), "custom quality");
                    Check(advanced("bvh_quality", "medium") == UiLang.T("中", "Medium"), "explicit tier retained");
                }
            }
            Call("SetComboByValue", profile, "default");
            mode.SelectedIndex = 0;
            Check(advanced("lighting_quality", "default") == "Default (Medium)", "Series S native tier");
            Check(advanced("texture_quality", "default") == "Default (Medium)", "Series S textures");
            Check(advanced("texture_distance_all", "default").Contains("Series S"), "no guessed Series S distance");
            Call("SetComboByValue", profile, "ps5");
            Check(advanced("lighting_quality", "default") == "Default (Medium)", "PS5 native tier");
            Check(advanced("texture_quality", "default") == "Default (High)", "PS5 textures");
            Check(advanced("texture_distance_all", "default").Contains("PS5"), "no guessed PS5 distance");
            Call("SetComboByValue", profile, "series-x");
            Check(advanced("lighting_quality", "default") == "Default (Medium)", "forced base wins");
            Call("SetComboByValue", combos["upscaler"], "off");
            Check(picture("taa") == "Default (2)", "native TAA");
            Call("SetComboByValue", combos["upscaler"], "fsr");
            Check(picture("taa").Contains("0, off") && picture("upscaler_mode").Contains("0.5"), "external TAA and default scale");
            int w, h, rw, rh, pct;
            double scale;
            Check(F10SettingsCatalog.TryComputeInternalRender("3840x2160", "fsr", "default",
                out w, out h, out rw, out rh, out scale, out pct) && scale == 0.5 && rw == 1920, "default preview");
            Call("SetComboByValue", combos["upscaler"], savedUpscaler);
            Call("SetComboByValue", profile, savedProfile);
            mode.SelectedIndex = savedMode;
            Call("SwitchUiLanguage", false, false);
        }

        static void CheckConsolePresets()
        {
            var cards = Field<List<PresetCard>>("presetCards");
            var buttons = Field<List<DarkButton>>("quickPresets");
            var ids = F10SettingsCatalog.RenderPresetIds;
            var choices = Field<DarkComboBox>("consolePreset").Items.Cast<SettingChoice>().Select(c => c.Value);
            Check(choices.SequenceEqual(ids) && cards.Select(c => c.ResId).SequenceEqual(ids) && buttons.Count == ids.Length, "preset entries");
            var mode = Field<DarkComboBox>("mode");
            int originalMode = mode.SelectedIndex;
            var defs = Field<Dictionary<string, SettingDef>>("AllSettingDefs");
            foreach (string id in ids)
            {
                var template = F10SettingsCatalog.BuildRenderPreset(id);
                Check(template.ConsoleBase == id, "preset base " + id);
                foreach (var pair in template.Values())
                    Check(defs[pair.Key].Choices.Any(c => c.Value == pair.Value), id + " invalid " + pair.Key + " " + pair.Value);
            }
            Call("SetComboByValue", Field<object>("cleanShadows"), "off");
            Call("SetSettingComboValue", "desired_fps", "60");
            foreach (string field in new[] { "optGpuPools", "optSunAtlas", "optRtReflections", "optRtLighting", "optRtShadows" })
                Field<DarkToggle>(field).Checked = true;
            var before = Options();
            foreach (bool en in new[] { false, true })
            {
                Call("SwitchUiLanguage", en, false);
                int lastQuick = Field<Label>("heroSummarySub").Right;
                int lastCard = 0;
                for (int i = 0; i < ids.Length; i++)
                {
                    var card = cards[i];
                    var quick = buttons[i];
                    Check(quick.Left >= lastQuick && quick.Right < Field<DarkButton>("undoPresetBtn").Left, "quick bounds " + i);
                    Check(quick.Text == card.TitleText && TextRenderer.MeasureText(quick.Text, quick.Font).Width <= quick.Width, "quick label " + i);
                    Check(card.Left >= lastCard && card.Right <= card.Parent.Width - 16 && card.Bottom < Field<Label>("presetContext").Top, "card bounds " + i);
                    lastQuick = quick.Right;
                    lastCard = card.Right;
                    Control control = en ? (Control)quick : card;
                    typeof(Control).GetMethod("OnClick", Flags).Invoke(control, new object[] { EventArgs.Empty });
                    string id = ids[i];
                    Check(cards.Count(c => c.Selected) == 1 && card.Selected && quick.Tone == ButtonTone.Primary, "selected " + id);
                    Check((bool)Call("IsRenderPresetMatched", id) && Options()["console_preset"] == id, "exact match " + id);
                    Check(mode.SelectedIndex == originalMode && (string)Call("GetSettingValue", "desired_fps") == "60", "timing and mode " + id);
                    var options = Options();
                    Check(before.All(kv => kv.Key == "console_preset" || kv.Value == options[kv.Key]), "independent options " + id);
                    Check(Field<Label>("presetContext").Text.Contains(en ? "reflections / lighting / shadows" : "反射 / 照明 / 阴影"), "switch summary " + id);
                    var snapshot = Field<object>("lastPresetSnapshot");
                    Call("ApplyRenderPreset", id, false);
                    Check(snapshot == Field<object>("lastPresetSnapshot"), "double click keeps undo " + id);
                }
            }
            mode.SelectedIndex = 1 - originalMode;
            Field<DarkToggle>("optGpuPools").Checked = false;
            var bluetooth = Field<DarkComboBox>("dualsenseBluetooth");
            bluetooth.SelectedIndex = bluetooth.SelectedIndex == 0 ? 1 : 0;
            int manual = bluetooth.SelectedIndex;
            Call("UndoLastPreset");
            Check(mode.SelectedIndex != originalMode && Field<bool>("hasUnsavedChanges"), "manual mode retained on undo");
            Check(Options()["gpu_pools"] == "off" && bluetooth.SelectedIndex == manual && (bool)Call("IsRenderPresetMatched", "ps5"), "undo keeps independent changes");
            Call("LoadAllSettings");
        }

        static void CheckTabs(bool english)
        {
            Call("SwitchUiLanguage", english, false);
            var chips = Children(window).OfType<FilterChip>().First(c => c.Text == (english ? "Tools" : "图形工具"))
                .Parent.Controls.OfType<FilterChip>().OrderBy(c => c.Left).ToList();
            Check(chips.Count == 8, "run tabs");
            foreach (int dpi in new int[] { 96, 120, 144, 192 })
            {
                int edge = 0;
                foreach (var chip in chips)
                {
                    Check(chip.Left >= edge, "overlap " + chip.Text);
                    edge = chip.Right;
                    using (var font = new Font(chip.Font.FontFamily, chip.Font.SizeInPoints * dpi / 72f,
                        chip.Font.Style, GraphicsUnit.Pixel))
                    {
                        int width = TextRenderer.MeasureText(chip.Text, font).Width;
                        int available = (int)Math.Round(chip.Width * dpi / 96f);
                        Check(width <= available, chip.Text + " at " + dpi + " dpi: " + width + " > " + available);
                    }
                }
            }
        }

        static void CheckBluetoothLayout(DarkComboBox bluetooth, bool english)
        {
            Call("SwitchUiLanguage", english, false);
            string[] labels = english ? new[] { "Off", "Audio Haptics Only", "Haptics + Speaker" }
                : new[] { "关", "仅音频触觉", "触觉+扬声器" };
            Check(bluetooth.Items.Cast<object>().Select(item => item.ToString()).SequenceEqual(labels), "Bluetooth choices translated");
            var pad = bluetooth.Parent;
            var controls = pad.Controls.Cast<Control>().ToArray();
            Check(controls.OfType<DarkComboBox>().Count() == 12 && controls.Contains(Field<DarkComboBox>("padDisconnect")), "pad controls");
            using (Graphics graphics = pad.CreateGraphics())
            {
                float scale = graphics.DpiX / 96f;
                int reserved = Math.Max(22, (int)Math.Round(24 * scale)) + Math.Max(8, (int)Math.Round(9 * scale)) + 4;
                foreach (var combo in controls.OfType<DarkComboBox>())
                    foreach (object item in combo.Items)
                        Check(TextRenderer.MeasureText(item.ToString(), combo.Font).Width <= combo.Width - reserved,
                            "pad choice width: " + item);
            }
            for (int i = 0; i < controls.Length; i++)
            {
                Control control = controls[i];
                Check(pad.ClientRectangle.Contains(control.Bounds), "pad control outside panel: " + control.AccessibleName);
                for (int j = 0; j < i; j++)
                    Check(!control.Bounds.IntersectsWith(controls[j].Bounds), "pad control overlap: " + control.AccessibleName);
                var label = control as Label;
                if (label != null)
                    Check(TextRenderer.MeasureText(label.Text, label.Font).Width <= label.Width, "pad label width: " + label.Text);
            }
            string tip = Field<ToolTip>("hints").GetToolTip(bluetooth);
            Check(tip.Contains(english ? "standard rumble" : "保留普通振动"), "Bluetooth hint translated");
        }

        static void CheckLaunchDefaults(string ini, Dictionary<string,string> defaults)
        {
            string original = File.ReadAllText(ini);
            var enabled = new[] { "smh_opt", "rdna_opt", "fg_cap_low_latency", "background_quiet",
                "pad_auto_switch", "ps_mute_menu", "photo_hdr_copy" };
            var disabled = new[] { "place_values", "auto_vrr", "external_pacing", "uav_clear", "heap_not_zeroed",
                "lighting_diag", "jitter_diag", "fsr_disable_custom" };
            File.WriteAllText(ini, "");
            Call("LoadAllSettings");
            var loaded = Options();
            Check(loaded["pad_disconnect"] == "grace", "neither disconnect key present");
            foreach (string key in enabled.Concat(disabled).Concat(new[] { "texevents_soft_mb", "fg_car_fix", "fg_edge_fix" }))
            {
                string expected = enabled.Contains(key) ? "on" : disabled.Contains(key) ? "off" : key == "texevents_soft_mb" ? "256" : "stock";
                Check(defaults[key] == expected && loaded[key] == expected, "launcher and template default " + key);
                string safe = key == "fsr_disable_custom" ? "on" : expected == "on" ? "off" : expected;
                Check((string)Call("RecoveryValue", key) == safe, "recovery " + key);
            }
            Call("SaveAllSettings");
            Check(!File.ReadAllText(ini).Contains("pad_disconnect"), "do not synthesize a disconnect override");
            Call("ApplyOptionValues", enabled.ToDictionary(k => k, k => "off"), true);
            Call("SaveAllSettings");
            Call("LoadAllSettings");
            Check(enabled.All(k => Options()[k] == "off"), "explicit off roundtrip");

            var fields = new[] { "fg_car_fix", "fg_edge_fix", "auto_vrr", "fg_cap_low_latency", "fsr_disable_custom" }
                .ToDictionary(k => k, k => new ComboBox { Text = "on" });
            try
            {
                Call("SetFsrPreset", fields, false);
                Check(fields.Values.All(c => c.Text == "off"), "external FSR linked overrides");
                string proxy = Directory.CreateDirectory(Path.Combine(Path.GetDirectoryName(ini), "proxy")).FullName;
                foreach (string part in new[] { "loader", "upscaler", "framegeneration" })
                    File.WriteAllText(Path.Combine(proxy, "amd_fidelityfx_" + part + "_dx12.dll"), "fixture");
                File.WriteAllText(Path.Combine(proxy, "rdna3_mlfg.ini"), "fixture");
                File.WriteAllLines(ini, new[] { "fsr_custom_path = " + proxy, "fsr_proxy = on", "fg_car_fix = off", "fg_edge_fix = off" });
                Call("LoadAllSettings");
                Field<DarkToggle>("hdrOutput").Checked = true;
                Call("ApplyFsrLinkSettings");
                Check(!Field<DarkToggle>("hdrOutput").Checked && (string)Call("GetSettingValue", "hdr") == "off" &&
                    (string)Call("GetSettingValue", "frame_generator") == "fsr" && (string)Call("GetSettingValue", "frame_generation") == "2x",
                    "FSR link forces SDR and FSR 2x");
                try { Call("SaveAllSettings"); throw new Exception("proxy accepted missing low-latency override"); }
                catch (InvalidOperationException e) { Check(e.Message.Contains("FSR"), "proxy failed for unrelated reason"); }
                Call("ApplyOptionValues", fields.ToDictionary(p => p.Key, p => p.Value.Text), true);
                Call("SaveAllSettings");
                Check(((Dictionary<string,string>)Call("ReadIniFlat", ini))["fg_cap_low_latency"] == "off", "link persists explicit low latency off");
                Call("SetFsrPreset", fields, true);
                Check(fields.All(p => p.Value.Text == (p.Key == "fsr_disable_custom" ? "on" : defaults[p.Key])), "official FSR restore");
            }
            finally { foreach (var box in fields.Values) box.Dispose(); }
            File.WriteAllText(ini, original);
            Call("LoadAllSettings");
        }

        static void CheckDisconnectPersistence(string ini)
        {
            var original = File.ReadAllText(ini);
            var other = File.ReadAllLines(ini).Where(line => !line.StartsWith("pad_disconnect", StringComparison.OrdinalIgnoreCase)).ToArray();
            var control = Field<DarkComboBox>("padDisconnect");
            Check(Options()["pad_disconnect"] == "grace" && !Options().ContainsKey("drop_pause"), "disconnect defaults");
            var modes = new[] { "normal", "pause", "grace" };
            foreach (string mode in new[] { "pause", "grace", "normal" })
            {
                Check((bool)Call("IsValidOptionValue", "pad_disconnect", mode), "valid disconnect " + mode);
                control.SelectedIndex = Array.IndexOf(modes, mode);
                Check(Options()["pad_disconnect"] == mode && Field<HashSet<string>>("dirtyOptionKeys").Contains("pad_disconnect"), "disconnect edit " + mode);
                Call("SaveAllSettings");
                Call("LoadAllSettings");
                Check(Options()["pad_disconnect"] == mode && ((Dictionary<string,string>)Call("ReadIniFlat", ini))["pad_disconnect"] == mode, "disconnect roundtrip " + mode);
            }
            Check(!(bool)Call("IsValidOptionValue", "pad_disconnect", "invalid"), "invalid disconnect");
            foreach (string key in new[] { "pad_auto_switch", "ps_mute_menu", "photo_hdr_copy" })
                Check((bool)Call("IsValidOptionValue", key, "on") && (bool)Call("IsValidOptionValue", key, "off") &&
                    !(bool)Call("IsValidOptionValue", key, "invalid"), "runtime switch " + key);
            foreach (var legacy in new[] { "off", "on", "invalid" })
            {
                Check((bool)Call("IsValidOptionValue", "drop_pause", legacy) == (legacy != "invalid"), "legacy validation " + legacy);
                foreach (var mode in new[] { null, "pause", "normal", "grace", "invalid" })
                {
                    var expected = mode == null ? (legacy == "on" ? "pause" : "normal") : mode == "invalid" ? "normal" : mode;
                    var fixture = other.Concat(new[] { "drop_pause = " + legacy, "DROP_PAUSE = " + legacy });
                    if (mode != null) fixture = fixture.Concat(new[] { "pad_disconnect = " + mode });
                    File.WriteAllLines(ini, fixture);
                    Call("LoadAllSettings");
                    Check(Options()["pad_disconnect"] == expected, "disconnect precedence " + legacy + "/" + mode);
                    Call("SaveAllSettings");
                    Call("SaveAllSettings");
                    var lines = File.ReadAllLines(ini);
                    Check(!lines.Any(line => line.TrimStart().StartsWith("drop_pause", StringComparison.OrdinalIgnoreCase)) &&
                        lines.Count(line => line.TrimStart().StartsWith("pad_disconnect", StringComparison.OrdinalIgnoreCase)) == 1 &&
                        ((Dictionary<string,string>)Call("ReadIniFlat", ini))["pad_disconnect"] == expected, "disconnect migration " + legacy + "/" + mode);
                }
            }
            File.WriteAllText(ini, original);
            Call("LoadAllSettings");
        }

        static void CheckBluetoothPersistence(string ini, DarkComboBox bluetooth)
        {
            const string key = "dualsense_bluetooth";
            File.WriteAllLines(ini, File.ReadLines(ini).Where(line => !line.StartsWith(key, StringComparison.Ordinal)).ToArray());
            Call("LoadAllSettings");
            Check(Options()[key] == "off", "legacy Bluetooth default");
            Call("SaveAllSettings");
            Check(!((Dictionary<string, string>)Call("ReadIniFlat", ini)).ContainsKey(key), "unchanged Bluetooth default added to legacy INI");

            foreach (string value in new[] { "haptics", "speaker", "off" })
            {
                if (value == "speaker") Import("[options]", key + " = \"SPEAKER\"");
                else Call("SetComboByValue", bluetooth, value);
                Check(Options()[key] == value && Field<HashSet<string>>("dirtyOptionKeys").Contains(key), "Bluetooth edit " + value);
                Call("SaveAllSettings");
                Check(((Dictionary<string, string>)Call("ReadIniFlat", ini))[key] == value, "Bluetooth on disk " + value);
                Call("LoadAllSettings");
                Check(Options()[key] == value && !Field<bool>("hasUnsavedChanges"), "Bluetooth reload " + value);
            }
        }

        [STAThread]
        static int Main(string[] args)
        {
            if (args.Length == 1 && args[0] == "child")
            {
                Console.Out.WriteLine(new string('A', 100000));
                Console.Error.WriteLine(new string('B', 100000));
                return 7;
            }
            if (args.Length == 1 && args[0] == "slow") { Thread.Sleep(5000); return 0; }
            try
            {
                Check(Thread.CurrentThread.GetApartmentState() == ApartmentState.STA, "STA");
                var psi = new ProcessStartInfo(Assembly.GetExecutingAssembly().Location, "child") {
                    UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true, RedirectStandardError = true
                };
                object[] run = { psi, 15000, 0 };
                string result = (string)Call("RunToolProcess", run);
                Check((int)run[2] == 7 && result == new string('A', 100000) + Environment.NewLine + new string('B', 100000), "pipe drain");
                psi.Arguments = "slow";
                try { Call("RunToolProcess", psi, 100, 0); throw new Exception("missing timeout"); }
                catch (TimeoutException) { checks++; }

                string root = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "Cinder");
                Check(!Directory.Exists(root), "test requires a fresh directory");
                Directory.CreateDirectory(Path.Combine(root, "bin"));
                foreach (string marker in new[] { @"bin\launch.ps1", @"bin\cinder.exe", "game_scarlett_master.exe" })
                    File.WriteAllBytes(Path.Combine(root, marker), new byte[0]);
                File.WriteAllText(Path.Combine(root, "game-dir.txt"), root);
                string ini = Path.Combine(root, "options.ini");
                File.Copy(args[0], ini);
                var defaults = (Dictionary<string, string>)Call("ReadIniFlat", ini);
                Check(defaults.Count == 153 && defaults["pad_disconnect"] == "grace" && !defaults.ContainsKey("drop_pause"), "INI key count");
                foreach (var kv in defaults)
                {
                    Check((bool)Call("IsValidOptionValue", kv.Key, kv.Value), "default " + kv.Key);
                    Check((bool)Call("IsValidOptionValue", kv.Key, "") == (kv.Key == "fsr_custom_path"), "empty " + kv.Key);
                }
                foreach (string key in new[] { "INPUT", "large_Pages", "GPU_QUEUE", "UNKNOWN", "heap_nonuniform" })
                    Check(!(bool)Call("IsValidOptionValue", key, "invalid"), "bad option " + key);
                foreach (string value in new[] { "auto", "on", "1", "haptics+speaker" })
                    Check(!(bool)Call("IsValidOptionValue", "dualsense_bluetooth", value), "bad Bluetooth mode " + value);
                const string path = @"D:\中文目录\Custom #1;A";
                string paths = Path.Combine(root, "paths.ini");
                File.WriteAllText(paths, "fsr_custom_path = \"" + path + "\" ; comment");
                Check(((Dictionary<string, string>)Call("ReadIniFlat", paths))["fsr_custom_path"] == path, "quoted INI");
                Call("WriteFlatIni", paths, new Dictionary<string, string> { { "fsr_custom_path", path } });
                Check(((Dictionary<string, string>)Call("ReadIniFlat", paths))["fsr_custom_path"] == path, "INI roundtrip");
                using (window = (MainWindow)Activator.CreateInstance(typeof(MainWindow), true))
                {
                    var expert = Field<DarkToggle>("runExpert");
                    Check(!expert.Checked, "expert default");
                    expert.Checked = true;
                    CheckTabs(false);
                    CheckTabs(true);
                    expert.Checked = false;
                    Check(!Field<bool>("hasUnsavedChanges"), "expert mode must not modify settings");
                    var input = Field<DarkComboBox>("input");
                    var haptics = Field<DarkComboBox>("dualsenseHaptics");
                    var bluetooth = Field<DarkComboBox>("dualsenseBluetooth");
                    Check(Options()["sparse_retain"] == "off" && !(bool)Call("IsValidOptionValue", "sparse_retain", "invalid"), "sparse_retain default and validation");
                    Check(Options()["async_log"] == "on" && !(bool)Call("IsValidOptionValue", "async_log", "invalid"), "async_log default and validation");
                    Check(Options()["key_pedals"] == "off" && !(bool)Call("IsValidOptionValue", "key_pedals", "invalid"), "key_pedals default and validation");
                    Check(Options()["pad_awake"] == "off" && !(bool)Call("IsValidOptionValue", "pad_awake", "invalid"), "pad_awake default and validation");
                    Check(Options()["retail_guards"] == "off" && !(bool)Call("IsValidOptionValue", "retail_guards", "invalid"), "retail_guards default and validation");
                    Check(Options()["no_mods"] == "off" && !(bool)Call("IsValidOptionValue", "no_mods", "invalid"), "no_mods default and validation");
                    CheckLaunchDefaults(ini, defaults);
                    CheckDisconnectPersistence(ini);
                    Check(Options()["dualsense_bluetooth"] == "off", "Bluetooth default");
                    CheckBluetoothLayout(bluetooth, false);
                    CheckBluetoothLayout(bluetooth, true);
                    bluetooth.SelectedIndex = 2;
                    int originalMode = input.SelectedIndex;
                    int originalHaptics = haptics.SelectedIndex;
                    foreach (var mode in new[] { 2, 3, 4, 0 })
                    {
                        input.SelectedIndex = mode;
                        Check(haptics.Enabled == (mode == 4 || mode == 0), "native HID gating " + mode);
                        Check(haptics.SelectedIndex == originalHaptics, "native HID preference kept");
                        Check(bluetooth.Enabled == haptics.Enabled, "Bluetooth HID gating " + mode);
                        Check(Options()["dualsense_bluetooth"] == "speaker", "Bluetooth preference kept");
                    }
                    input.SelectedIndex = originalMode;
                    CheckBluetoothPersistence(ini, bluetooth);
                    Call("LoadSettingsFrom", new Dictionary<string, string>());
                    Check(F10SettingsCatalog.RenderPresetIds.SequenceEqual(new[] { "default", "series-s", "series-x", "ps5", "ps5-pro" }), "five presets");
                    Check(F10SettingsCatalog.RecommendedPresetId(0, 16, 8) == "default" &&
                        F10SettingsCatalog.RecommendedPresetId(8, 16, 8) == "series-s" &&
                        F10SettingsCatalog.RecommendedPresetId(12, 24, 8) == "series-x" &&
                        F10SettingsCatalog.RecommendedPresetId(20, 48, 12) == "ps5" &&
                        F10SettingsCatalog.RecommendedPresetId(24, 48, 16) == "ps5-pro", "recommend available presets");
                    try { F10SettingsCatalog.BuildRenderPreset("ps5pro_experimental"); throw new Exception("retired preset"); }
                    catch (ArgumentException) { checks++; }
                    try { F10SettingsCatalog.BuildRenderPreset("removed"); throw new Exception("invalid preset"); }
                    catch (ArgumentException) { checks++; }
                    var independent = new Dictionary<string, string> {
                        { "resolution", "1920x1080" }, { "upscaler", "fsr" }, { "upscaler_mode", "balanced" },
                        { "upscaler_sharpening", "0.3" }, { "frame_generation", "2x" }, { "frame_generator", "fsr" }, { "language", "en" }
                    };
                    foreach (string id in F10SettingsCatalog.RenderPresetIds)
                        Check(!F10SettingsCatalog.BuildRenderPreset(id).Values().Any(kv => independent.ContainsKey(kv.Key)), "independent core " + id);
                    Check((string)Call("ChooseDisplayResolution", new Size(3840, 2160)) == "3840x2160", "4K");
                    Check((string)Call("ChooseDisplayResolution", new Size(3440, 1440)) == "3440x1440", "ultrawide");
                    Check((string)Call("ChooseDisplayResolution", new Size(1366, 768)) == "1280x720", "unsupported size");
                    Check((string)Call("ChooseDisplayResolution", Size.Empty) == "default", "unavailable display");
                    Call("EnsureTabBuilt", 1);
                    Call("EnsureTabBuilt", 2);
                    CheckObservedDefaults(root);
                    CheckDefaultLabels();
                    CheckGraphicsAdvice(root);
                    CheckConsolePresets();
                    Check(Field<string>("selectedPictureSection") == "全部", "picture defaults");
                    var worldKeys = new[] { "ped_density", "traffic_density", "parked_density", "heat_haze" };
                    foreach (string key in worldKeys)
                    {
                        Check(F10SettingsCatalog.PictureSettings.Count(d => d.Key == key) == 1, "world setting " + key);
                        Check((string)Call("GetSettingValue", key) == "default", "world default " + key);
                        foreach (string preset in F10SettingsCatalog.RenderPresetIds)
                            Check(!F10SettingsCatalog.BuildRenderPreset(preset).Values().Any(p => p.Key == key), "world setting protected " + key);
                    }
                    foreach (bool english in new[] { false, true })
                    {
                        Call("SwitchUiLanguage", english, false);
                        var filters = Field<List<FilterChip>>("pictureSectionChips");
                        Check(filters.Count(c => c.ValueTag == "环境与交通") == 1, "world filter");
                        foreach (var chip in filters)
                        {
                            Check(chip.Right <= Field<DarkToggle>("pictureExpert").Left, "picture filter bounds");
                            Check(TextRenderer.MeasureText(chip.Text, chip.Font).Width <= chip.Width, "picture label " + chip.Text);
                        }
                    }
                    var hazeGate = Field<DarkToggle>("heatHaze");
                    var hazeChoice = Field<Dictionary<string,DarkComboBox>>("settingCombos")["heat_haze"];
                    Check(hazeGate.Checked && hazeChoice.Enabled, "heat haze follows F10");
                    hazeGate.Checked = false;
                    Check(!hazeChoice.Enabled, "heat haze locked");
                    hazeGate.Checked = true;
                    Check(hazeChoice.Enabled, "heat haze unlocked");
                    Call("ApplyRenderPreset", "default", false);
                    Call("SetSettingComboValue", "traffic_density", "0.7");
                    Call("UndoLastPreset");
                    Check((string)Call("GetSettingValue", "traffic_density") == "0.7", "preserve traffic edit on undo");
                    Call("LoadSettingsFrom", new Dictionary<string, string>());
                    Check(!Field<DarkToggle>("advancedExpert").Checked && !Field<DarkToggle>("pictureExpert").Checked, "compact defaults");
                    var old = Options();
                    foreach (string bad in new[] { "GPU_QUEUE = \"INVALID\"", "PIPELINE_WAIT_MS = \"9\"", "large_pages = \"unclosed", "dualsense_bluetooth = \"on\"" })
                    {
                        Import("[options]", "pipeline_wait_ms = \"25\"", bad);
                        Check(Options()["pipeline_wait_ms"] == old["pipeline_wait_ms"], "partial import " + bad);
                        Check(Options()["dualsense_bluetooth"] == old["dualsense_bluetooth"], "Bluetooth changed after invalid import");
                        Check(Field<object>("lastPresetSnapshot") == null && !Field<bool>("hasUnsavedChanges"), "invalid import mutated state");
                    }
                    Import("[options]", "pipeline_wait_ms = \"25\"", "keep_world_load = \"off\"");
                    Check(Options()["pipeline_wait_ms"] == "25" && Options()["keep_world_load"] == "off", "custom pair");
                    Import("[options]", "pipeline_wait_ms = \"40\"");
                    Check(Options()["keep_world_load"] == "off", "partial pair");
                    Call("UndoLastPreset");
                    Check(Options()["pipeline_wait_ms"] == "25", "undo partial pair");
                    Call("ApplyRenderPreset", "ps5-pro", false);
                    Check(Field<object>("lastPresetSnapshot") != null, "snapshot created");
                    Call("SaveAllSettings");
                    Check(Field<object>("lastPresetSnapshot") == null, "save invalidation");
                    var disk = (Dictionary<string, string>)Call("ReadIniFlat", ini);
                    Check(disk["pipeline_wait_ms"] == "25" && disk["keep_world_load"] == "off", "persist custom pair");
                    Call("UndoLastPreset");
                    Check(!Field<bool>("hasUnsavedChanges"), "undo after save");
                    Call("SavePresetSnapshot");
                    Call("LoadSettingsFrom", new Dictionary<string, string>());
                    Check(Field<object>("lastPresetSnapshot") == null, "reload invalidation");
                    Call("SetComboByValue", Field<object>("cleanShadows"), "on");
                    Call("ApplyRenderPreset", "ps5-pro", false);
                    Check((bool)Call("IsRenderPresetMatched", "ps5-pro"), "low shadow match");
                    Call("SetSettingComboValue", "rt_local_shadows", "medium");
                    Check(!(bool)Call("IsRenderPresetMatched", "ps5-pro"), "medium false positive");
                    Call("UndoLastPreset");
                    Call("SetSettingComboValue", "resolution", "2560x1440");
                    Call("SetSettingComboValue", "film_grain", "on");
                    Call("ApplyRenderPreset", "ps5-pro", false);
                    Check(Options()["console_preset"] == "ps5-pro" && Options()["neural_rendering"] == "off", "base + NR independent");
                    Check((string)Call("GetSettingValue", "film_grain") == "default", "stale grain");
                    var combos = Field<Dictionary<string, DarkComboBox>>("settingCombos");
                    foreach (var kv in independent) Call("SetComboByValue", combos[kv.Key], kv.Value);
                    Check((bool)Call("IsRenderPresetMatched", "ps5-pro"), "core edits changed Pro match");
                    Call("ApplyRenderPreset", "default", false);
                    Check((bool)Call("IsRenderPresetMatched", "default") && Options()["console_preset"] == "default", "restore stock");
                    foreach (var kv in independent)
                        Check((string)Call("GetSettingValue", kv.Key) == kv.Value, "stock changed " + kv.Key);
                    foreach (var kv in independent) Call("SetComboByValue", combos[kv.Key], "default");
                    Check((bool)Call("IsRenderPresetMatched", "default"), "core edits changed stock match");
                    Call("SetComboByValue", Field<object>("consolePreset"), "ps5-pro");
                    Check(!(bool)Call("IsRenderPresetMatched", "default"), "wrong stock base");
                    Call("UndoLastPreset");
                    Check((bool)Call("IsRenderPresetMatched", "ps5-pro"), "undo restores base");
                    foreach (var kv in independent)
                        Check((string)Call("GetSettingValue", kv.Key) == "default" && Field<HashSet<string>>("dirtySettingKeys").Contains(kv.Key),
                            "undo reverted core edit " + kv.Key);
                    string auto = (string)Call("EffectiveResolution");
                    Call("SaveAllSettings");
                    string settingsFile = (string)Call("EnsureSettingsIniPath");
                    Check(((Dictionary<string, string>)Call("ReadSettingsIni", settingsFile))["resolution"] == auto, "auto disk size");
                    Call("LoadAllSettings");
                    Check((string)Call("GetSettingValue", "resolution") == "default", "auto reload");
                    if (auto != "default")
                    {
                        var aspect = Field<DarkComboBox>("resolutionAspectFilter");
                        aspect.SelectedIndex = 2;
                        Check(((SettingChoice)combos["resolution"].SelectedItem).Value == "default", "filter hid auto");
                        aspect.SelectedIndex = 0;
                        Call("SetComboByValue", combos["resolution"], auto);
                        Call("SaveAllSettings");
                        Call("LoadAllSettings");
                        Check((string)Call("GetSettingValue", "resolution") == auto, "manual selection of desktop size");
                        Call("SetComboByValue", combos["resolution"], "default");
                        Call("SaveAllSettings");
                        string other = auto == "1920x1080" ? "2560x1440" : "1920x1080";
                        // Simulate a previous automatic save on a different primary display.
                        string otherSizeIni = "[picture]" + Environment.NewLine + "resolution = " + other;
                        File.WriteAllText(settingsFile, otherSizeIni);
                        Field<System.Xml.Linq.XElement>("state").SetAttributeValue("auto_resolution", other);
                        Call("LoadAllSettings");
                        Check((string)Call("GetSettingValue", "resolution") == "default", "changed display lost auto");
                        Call("SaveAllSettings");
                        Check(((Dictionary<string, string>)Call("ReadSettingsIni", settingsFile))["resolution"] == auto,
                            "display change did not update output");
                        File.WriteAllText(settingsFile, otherSizeIni);
                        Call("SaveAllSettings");
                        Check(((Dictionary<string, string>)Call("ReadSettingsIni", settingsFile))["resolution"] == other,
                            "auto overwrote external edit");
                        Call("MergeDiskF10SettingsAfterExit");
                        Check((string)Call("GetSettingValue", "resolution") == other, "manual F10 resolution");
                    }
                    string nr = Path.Combine(root, "bin", "nr");
                    Directory.CreateDirectory(Path.Combine(nr, "dlssnr-amd"));
                    File.WriteAllText(Path.Combine(root, "user.env"), "CINDER_NR_PATH = \"bin/nr\"");
                    Check(((string)Call("NeuralRenderingProblem")).Contains("vodka_nr.dll"), "missing nr");
                    File.WriteAllText(Path.Combine(nr, "vodka_nr.dll"), "fixture");
                    Check(((string)Call("NeuralRenderingProblem")).Contains("CC_SMALL_FP8.bin"), "missing model");
                    string model = Path.Combine(nr, "dlssnr-amd", "CC_SILVER_AARDWOLD.bin");
                    File.WriteAllBytes(model, new byte[0]);
                    Check(((string)Call("NeuralRenderingProblem")).Contains("CC_SMALL_FP8.bin"), "empty model");
                    File.WriteAllText(model, "fixture");
                    string actualGpu = Field<string>("detectedGpuName");
                    typeof(MainWindow).GetField("detectedGpuName", Flags).SetValue(window, "AMD Radeon RX 7900 XT");
                    Check(Call("NeuralRenderingProblem") == null, "alternate model present");
                    typeof(MainWindow).GetField("detectedGpuName", Flags).SetValue(window, "AMD Radeon RX 6800");
                    Check(Call("NeuralRenderingProblem") != null, "unsupported NR GPU");
                    typeof(MainWindow).GetField("detectedGpuName", Flags).SetValue(window, actualGpu);
                    File.AppendAllText(Path.Combine(root, "user.env"), "\r\nCINDER_XESS_PATH = bin/nr");
                    Check(!(bool)Call("HasXeSrRuntime"), "missing XeSS in override");
                    File.WriteAllText(Path.Combine(nr, "libxess.dll"), "fixture");
                    Check((bool)Call("HasXeSrRuntime"), "XeSS override");
                    string saved = File.ReadAllText(ini);
                    foreach (string key in new[] { "frame_rate", "hdr", "mesh_link", "heap_nonuniform", "dualsense_bluetooth" })
                    {
                        File.WriteAllText(ini, saved + Environment.NewLine + key + " = ");
                        try { Call("SaveAllSettings"); throw new Exception("accepted empty " + key); }
                        catch (InvalidOperationException e) { Check(e.Message.Contains(key), "wrong error: " + e.Message); }
                    }
                }
                Console.WriteLine("Wave 6 launcher checks passed: " + checks);
                return 0;
            }
            catch (Exception ex) { Console.Error.WriteLine(ex); return 1; }
        }
    }
}
