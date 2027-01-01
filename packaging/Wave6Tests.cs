// Compiled with the three launcher sources and an explicit test entry point.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Forms;
using System.Xml.Linq;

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
            File.AppendAllText(log, "host device: selected adapter=Example GPU XT vendor=0x1\nthe card\u0027s own in use 1 MB of a budget of 5400 MB\n");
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
            int[] boundaries = { 4500, 6500, 9000, 12500, 15000 };
            int[] levels = { 1, 3, 4, 6, 7, 8 };
            for (int i=0; i<boundaries.Length; i++)
            {
                int budget = boundaries[i]+1024;
                Check(GraphicsAdvice.Build(24,budget-1,12,5000000,5000000,false,false,-1).Recommended == levels[i]
                    && GraphicsAdvice.Build(24,budget,12,5000000,5000000,false,false,-1).Recommended == levels[i+1], "budget boundaries");
            }
            Check(GraphicsAdvice.Build(20,16067,12,8294400,3686400,true,false,-1).Recommended == 7, "4K quality FG example");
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

        // Drive the real modal buttons in the isolated STA fixture.
        static void Review(Action open, Action<Form> inspect, bool required = true)
        {
            bool shown = false;
            Exception failure = null;
            using (var timer = new System.Windows.Forms.Timer { Interval = 60 })
            {
                timer.Tick += delegate
                {
                    var dialog = Application.OpenForms.Cast<Form>().LastOrDefault(f => f.Modal);
                    if (dialog == null) return;
                    timer.Stop();
                    shown = true;
                    try { inspect(dialog); }
                    catch (Exception e) { failure = e; }
                    finally { if (dialog.DialogResult == DialogResult.None) dialog.DialogResult = DialogResult.Cancel; }
                };
                timer.Start();
                open();
            }
            if (failure != null) throw failure;
            Check(!required || shown, "preview missing");
        }

        static void AcceptPreset(Form dialog)
        {
            Check(dialog.Name == "PresetReview", "preset preview");
            ((Button)dialog.Controls["ApplyPreset"]).PerformClick();
        }

        static void CheckDeltaTable()
        {
            var ids = F10SettingsCatalog.RenderPresetIds;
            var expected = new Dictionary<string,string>();
            foreach (var id in ids)
            {
                if (id == "series-s")
                {
                    expected["texture_detail"] = "full";
                    expected["texture_upgrades_a_frame"] = "2";
                    expected["water_reflection_res_x"] = "256";
                    expected["water_reflection_res_y"] = "128";
                }
                if (id == "series-x")
                {
                    expected.Clear();
                    expected["texture_detail"] = "full";
                    expected["reflection_quality"] = expected["local_shadow_quality"] = expected["hair_simulation_quality"] = "medium";
                    expected["vehicle_texture_limit"] = "high";
                }
                if (id == "ps5")
                {
                    expected["reflection_quality"] = expected["terrain_quality"] = expected["local_shadow_quality"] = "high";
                    expected["ssro_sample_count"] = "4";
                    expected["water_reflection_res_x"] = "512";
                    expected["water_reflection_res_y"] = "256";
                }
                if (id == "ps5-pro")
                {
                    expected["local_shadow_quality"] = "medium";
                    expected["water_reflection_res_x"] = "1024";
                    expected["water_reflection_res_y"] = "512";
                    expected["rt_local_shadows"] = "low";
                    expected["bvh_quality"] = "medium";
                }
                var all = F10SettingsCatalog.BuildRenderPreset(id).Values().ToDictionary(kv => kv.Key, kv => kv.Value);
                Check(all.Count == 97 && all.Count(kv => kv.Value != "default") == expected.Count &&
                    expected.All(kv => all[kv.Key] == kv.Value), "exact table " + id);
                foreach (var protectedKey in new[] { "resolution","upscaler","upscaler_mode","upscaler_sharpening","frame_generation",
                    "frame_generator","frame_rate","desired_fps","hdr","language","traffic_density","ped_density","parked_density","fov_first_vehicle" })
                    Check(!all.ContainsKey(protectedKey), "protected " + protectedKey);
            }
            Check(NativePictureDefaults.Lookup("series-x","ssro_sample_count") == "2" &&
                NativePictureDefaults.Lookup("series-x","water_reflection_res_x") == "512" &&
                NativePictureDefaults.Lookup("series-x","water_reflection_res_y") == "256" &&
                NativePictureDefaults.Lookup("ps5-pro","global_illumination_quality") == "high" &&
                NativePictureDefaults.Lookup("ps5-pro","rt_directional_shadows") == "high", "native quality");
            foreach (int i in new[] {0,1,2})
            {
                int[][] thresholds = { new[] {12,24,8}, new[] {16,32,12}, new[] {24,32,16} };
                for (int j=0; j<3; j++)
                {
                    var row = (int[])thresholds[i].Clone();
                    Check(F10SettingsCatalog.RecommendedPresetId(row[0],row[1],row[2]) == ids[i+2], "threshold inclusive");
                    row[j]--;
                    // PS5 and Pro both require 32 GiB RAM.
                    Check(F10SettingsCatalog.RecommendedPresetId(row[0],row[1],row[2]) == (i == 2 && j == 1 ? "series-x" : ids[i+1]), "below threshold");
                    row[j] = 0;
                    Check(F10SettingsCatalog.RecommendedPresetId(row[0],row[1],row[2]) == "default", "missing hardware");
                }
            }
            var reason = F10SettingsCatalog.NextPresetRequirements(20,48,12);
            Check(reason.Contains("24") && reason.Contains("16") && !reason.Contains("32"), "upgrade limits");
        }

        static void CheckPresetReviews()
        {
            CheckDeltaTable();
            string detected = Field<string>("detectedGpuName");
            Call("SetComboByValue", Field<object>("cleanShadows"), "auto");
            typeof(MainWindow).GetField("detectedGpuName", Flags).SetValue(window, "AMD Radeon RX 9070 XT");
            Check((bool)Call("IsCleanShadowsEffective"), "automatic RDNA4 protection");
            typeof(MainWindow).GetField("detectedGpuName", Flags).SetValue(window, "AMD Radeon RX 7900 XT");
            Check(!(bool)Call("IsCleanShadowsEffective"), "automatic RDNA3");
            typeof(MainWindow).GetField("detectedGpuName", Flags).SetValue(window, detected);
            var state = Field<Dictionary<string,string>>("settingsValues");
            var cards = Field<List<PresetCard>>("presetCards");
            Action<string> choose = id => typeof(Control).GetMethod("OnClick", Flags).Invoke(cards.Single(c => c.ResId == id), new object[] { EventArgs.Empty });
            Call("SetComboByValue", Field<object>("cleanShadows"), "off");
            Call("ApplyRenderPreset", "ps5-pro", false);
            Call("SetSettingComboValue","rt_local_shadows","medium");
            Call("SetSettingComboValue","resolution","3840x2160");
            Call("SetSettingComboValue","upscaler_mode","quality");
            Call("SetSettingComboValue","frame_generator","xess");
            Call("SetSettingComboValue","frame_generation","2x");
            Check(!(bool)Call("IsRenderPresetMatched","ps5-pro"), "old Pro must be custom");
            var snapshot = Field<object>("lastPresetSnapshot");
            var values = new Dictionary<string,string>(state);
            var dirty = new HashSet<string>(Field<HashSet<string>>("dirtySettingKeys"));
            Review(() => choose("ps5-pro"), dlg =>
            {
                var row = Children(dlg).OfType<DarkToggle>().Single();
                Check(row.Name == "rt_local_shadows" && !row.Checked, "old Pro preview only");
                row.Checked = true;
                Check(!dlg.Controls["ApplyPreset"].Enabled, "all kept disables apply");
                dlg.CancelButton.PerformClick();
            });
            Check(values.SequenceEqual(state) && dirty.SetEquals(Field<HashSet<string>>("dirtySettingKeys")) &&
                snapshot == Field<object>("lastPresetSnapshot"), "cancel preserves changes and undo");
            Review(() => choose("ps5-pro"), AcceptPreset);
            Check(state["rt_local_shadows"] == "low" && state["resolution"] == "3840x2160", "new Pro");
            Call("UndoLastPreset");
            Check(state["rt_local_shadows"] == "medium", "undo Pro");
            Call("SetComboByValue", Field<object>("cleanShadows"), "on");
            Review(() => choose("ps5-pro"), dlg => {
                Check(!Children(dlg).OfType<DarkToggle>().Any(), "cannot bypass clean shadows");
                AcceptPreset(dlg);
            });
            Call("ApplyRenderPreset", "ps5", false);
            Call("SetSettingComboValue","water_reflection_res_x","1024");
            Call("SetSettingComboValue","water_reflection_res_y","512");
            Call("SetSettingComboValue","film_grain","off");
            Call("SetSettingComboValue","object_detail_distance","0.75");
            Call("SetSettingComboValue","taa","invalid");
            Review(() => choose("ps5"), dlg =>
            {
                var rows = Children(dlg).OfType<DarkToggle>().ToDictionary(c => c.Name);
                Check(rows.Count == 5 && !rows["water_reflection_res_x"].Checked && !rows["water_reflection_res_y"].Checked,
                    "legacy water not classified as manual");
                Check(rows["film_grain"].Checked && rows["object_detail_distance"].Checked && rows["taa"].Checked, "keep edits by default");
                rows["taa"].Checked = false;
                AcceptPreset(dlg);
            });
            Check(state["water_reflection_res_x"] == "512" && state["water_reflection_res_y"] == "256" && state["taa"] == "default"
                && state["film_grain"] == "off" && state["object_detail_distance"] == "0.75" && !(bool)Call("IsRenderPresetMatched","ps5")
                && (string)Call("PictureBase") == "ps5", "keep and custom");
            Call("SetSettingComboValue","film_grain","on");
            Call("UndoLastPreset");
            Check(state["water_reflection_res_x"] == "1024" && state["taa"] == "invalid" && state["film_grain"] == "on", "undo touches changed keys only");
            foreach (var from in F10SettingsCatalog.RenderPresetIds)
            {
                Call("ApplyRenderPreset", from, false);
                foreach (var to in F10SettingsCatalog.RenderPresetIds.Where(id => id != from))
                {
                    Call("ApplyRenderPreset", to, false);
                    Check((bool)Call("IsRenderPresetMatched", to) && state["frame_generator"] == "xess" &&
                        state["frame_generation"] == "2x" && state["resolution"] == "3840x2160", from+" to "+to);
                    Call("UndoLastPreset");
                    Check((bool)Call("IsRenderPresetMatched", from), "round trip "+from);
                }
            }
            Call("LoadAllSettings");
            const string report = "  resolution : 3840x2160 -> 2560x1440\n  resolution : other -> 1920x1080\n  frame_generation : default -> 4x\n  upscaler_mode : default -> quality";
            Check(MainWindow.CommunityProposals(report).Count == 2 && MainWindow.CommunityProposals("  resolution : x -> broken").Count == 0, "validation and duplicate");
            foreach (bool en in new[] { false, true })
            {
                Call("SwitchUiLanguage",en,false);
                Call("SetSettingComboValue","film_grain","off");
                Review(() => Call("ShowHardwareReport",report,0), outer =>
                {
                    var preview = outer.Controls.OfType<DarkButton>().Single(b => b.Tone == ButtonTone.Primary);
                    Review(() => preview.PerformClick(), inner =>
                    {
                        Check(inner.Name == "PresetReview", "hardware suggestion goes through review");
                        inner.CancelButton.PerformClick();
                    });
                    Check(outer.DialogResult == DialogResult.None && state["film_grain"] == "off","cancel stays on advice");
                    outer.CancelButton.PerformClick();
                });
                foreach (var res in new[] { "3840x2160", "1920x1080", "default" })
                {
                    Call("SetSettingComboValue","resolution",res);
                    string fg = state["frame_generation"];
                    Review(() => Call("ShowHardwareReport", report, 0), dlg =>
                    {
                        Check(!((DarkToggle)dlg.Controls["IncludeResolution"]).Checked, "resolution opt-in");
                        ((Button)dlg.Controls["ImportCommunity"]).PerformClick();
                    });
                    Check(state["resolution"] == res && state["frame_generation"] == fg && state["upscaler_mode"] == "quality"
                        && !Field<HashSet<string>>("dirtySettingKeys").Contains("resolution"), "default community import "+res);
                }
                Call("SetSettingComboValue","resolution","3840x2160");
                Review(() => Call("ShowHardwareReport", "  resolution : 3840x2160 -> 2560x1440", 0), dlg =>
                {
                    var button = (Button)dlg.Controls["ImportCommunity"];
                    Check(!button.Enabled, "resolution alone disabled");
                    ((DarkToggle)dlg.Controls["IncludeResolution"]).Checked = true;
                    Check(button.Enabled, "resolution selected");
                    button.PerformClick();
                });
                Check(state["resolution"] == "2560x1440", "explicit output opt-in");
                Call("UndoLastPreset");
                Check(state["resolution"] == "3840x2160", "undo community resolution");
                int priorMode = Field<DarkComboBox>("mode").SelectedIndex;
                string stream = Options()["stream_budget"];
                Call("ApplyRecommendedProposals", MainWindow.CommunityProposals("  console : x -> series-s\n  stream_budget : default -> 3072"), false);
                Check(Options()["stream_budget"] == "3072" && Field<DarkComboBox>("mode").SelectedIndex == 0, "community runtime choices");
                Call("SetSettingComboValue","language","en");
                Call("UndoLastPreset");
                Check(Options()["stream_budget"] == stream && Field<DarkComboBox>("mode").SelectedIndex == priorMode && state["language"] == "en", "undo runtime choices only");
                var runtime = Options();
                Call("ApplyHardwareRuntimeRecommendations");
                Check(state["resolution"] == "3840x2160" && Options()["console_preset"] == runtime["console_preset"], "hardware scope");
                Call("UndoLastPreset");
                var after = Options();
                Check(Field<DarkComboBox>("mode").SelectedIndex == priorMode && runtime.All(kv => after[kv.Key] == kv.Value), "hardware undo");
                Review(() => Call("ShowQualityAdvisor"), dlg => dlg.CancelButton.PerformClick());
                Call("LoadAllSettings");
                foreach (var pair in F10SettingsCatalog.BuildRenderPreset("default").Values())
                    state[pair.Key] = "invalid";
                Review(() => choose("default"), dlg =>
                {
                    var list = dlg.Controls.OfType<Panel>().Single(p => p.AutoScroll);
                    var end = list.Controls.OfType<DarkToggle>().Last();
                    Check(list.VerticalScroll.Visible && !list.HorizontalScroll.Visible && end.Bottom > list.Height, "vertical scroll only");
                    list.ScrollControlIntoView(end);
                    Check(end.Top >= 0 && end.Bottom <= list.ClientSize.Height, "last row reachable");
                    dlg.CancelButton.PerformClick();
                });
                Call("LoadAllSettings");
            }
        }

        static void CheckLegacyDisk(string root)
        {
            string ini = Field<string>("settingsIniPath");
            string opt = Path.Combine(root, "options.ini");
            Check(Path.GetFullPath(ini).StartsWith(root + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase), "fixture only");
            var oldIni = File.ReadAllBytes(ini);
            var oldOpt = File.ReadAllBytes(opt);
            try
            {
                Call("SetSettingComboValue","resolution","3840x2160");
                Call("SetSettingDirty","resolution");
                Call("SaveAllSettings");
                Call("WriteFlatIni", opt, new Dictionary<string,string> { { "console_preset","ps5-pro" }, { "clean_shadows","off" } });
                const string old = "[picture]\nresolution = 3840x2160\ntexture_detail = full\nupscaler_mode = quality\nframe_generator = xess\nframe_generation = 2x\n" +
                    "[untested]\nreflection_quality = high\nlocal_shadow_quality = medium\nterrain_quality = high\nssro_sample_count = 4\n" +
                    "water_reflection_res_x = 1024\nwater_reflection_res_y = 512\nvehicle_texture_limit = high\nhair_simulation_quality = medium\n" +
                    "bvh_quality = medium\nrt_local_shadows = medium\n";
                File.WriteAllText(ini, old);
                Call("LoadAllSettings");
                Check((string)Call("GetSettingValue","resolution") == "3840x2160" && !(bool)Call("IsRenderPresetMatched","ps5-pro"), "explicit legacy 4K");
                var before = File.ReadAllBytes(ini);
                Review(() => Call("ApplyRenderPreset","ps5-pro",true), dlg => dlg.CancelButton.PerformClick());
                Check(!Field<bool>("hasUnsavedChanges") && Field<object>("lastPresetSnapshot") == null && before.SequenceEqual(File.ReadAllBytes(ini)), "no migration on cancel");
                Call("ApplyRecommendedProposals",MainWindow.CommunityProposals("  resolution : 3840x2160 -> 2560x1440\n  upscaler_mode : default -> quality"),false);
                Call("SaveAllSettings");
                Check(File.ReadAllText(ini).Contains("resolution = 3840x2160") && File.ReadAllText(ini).Contains("rt_local_shadows = medium"),"manual 4K and old shadow survive save");
                Review(() => Call("ApplyRenderPreset","ps5-pro",true), dlg => {
                    Check(Children(dlg).OfType<DarkToggle>().Single().Name == "rt_local_shadows","sparse fixture single change");
                    AcceptPreset(dlg);
                });
                Check(Field<HashSet<string>>("dirtySettingKeys").SetEquals(new[] {"rt_local_shadows"}), "only write reviewed keys");
                Call("SaveAllSettings");
                Call("LoadAllSettings");
                var disk = (Dictionary<string,string>)Call("ReadSettingsIni",ini);
                Check((bool)Call("IsRenderPresetMatched","ps5-pro") && disk["rt_local_shadows"] == "low" && !disk.ContainsKey("grass_lod")
                    && disk["resolution"] == "3840x2160" && disk["frame_generator"] == "xess" && disk["frame_generation"] == "2x","sparse save round trip");
            }
            finally
            {
                File.WriteAllBytes(ini,oldIni);
                File.WriteAllBytes(opt,oldOpt);
                Call("LoadAllSettings");
            }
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
                    Check(quick.Left >= lastQuick && quick.Right <= quick.Parent.ClientSize.Width - 16 && Field<DarkButton>("undoPresetBtn").Parent == Field<DarkButton>("save").Parent, "quick bounds " + i);
                    Check(quick.Text == card.TitleText && TextRenderer.MeasureText(quick.Text, quick.Font).Width <= quick.Width, "quick label " + i);
                    Check(card.Left >= lastCard && card.Right <= card.Parent.Width - 16 && card.Bottom < Field<Label>("presetContext").Top, "card bounds " + i);
                    lastQuick = quick.Right;
                    lastCard = card.Right;
                    Control control = en ? (Control)quick : card;
                    Review(() => typeof(Control).GetMethod("OnClick", Flags).Invoke(control, new object[] { EventArgs.Empty }), AcceptPreset, i != 0 || en);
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
            var runCard = Children(window).OfType<FilterChip>().First(c => c.Text == (english ? "Tools" : "图形工具")).Parent;
            var low = Field<FilterChip[]>("runChips")[6];
            var chips = runCard.Controls.OfType<FilterChip>().Where(c => c != low).OrderBy(c => c.Left).ToList();
            Check(runCard.Controls.OfType<FilterChip>().Count() == 7, "six regular tabs plus Low-Spec");
            Check(chips.Count == 6, "streamlined run tabs");
            var runExpert = Field<DarkToggle>("runExpert");
            var hwAuto = Field<DarkToggle>("hardwareAutoAdapt");
            Check(hwAuto.Parent == runCard && hwAuto.Left >= runExpert.Right, "hw auto toggle bounds");
            Check(!hwAuto.Bounds.IntersectsWith(runExpert.Bounds), "hw auto toggle overlap");
            var labels = Children(window).OfType<Label>().Select(c => c.Text).ToList();
            Check(labels.Contains(english ? "Frame Generation and Swap Chain" : "帧生成与交换链"), "FG heading");
            Check(labels.Contains(english ? "Higher XeSS multipliers modify a third-party DLL in memory. The default is 2×. Enable the patch explicitly to go higher."
                : "高倍率 XeSS 会修改第三方 DLL 内存，默认保持 2×，需要明确开启补丁。"), "XeSS patch warning");
            Check(labels.Contains(english ? "Trigger Style" : "自适应扳机风格"), "trigger style heading");
            var hiddenHost = Field<Panel>("hiddenOptionHost");
            Check(!hiddenHost.Visible, "hidden legacy option host stays invisible");
            foreach (string retired in new[] { "treeTrace", "streamTrace", "stagingGpuUpload", "neuralRendering",
                "rainFix", "remapReadBackoff", "sparseRetain", "asyncLog", "rtCompactPrebuilt", "rdna3LodCrossfade" })
            {
                Control ctrl = Field<Control>(retired);
                Check(ctrl.Parent == hiddenHost && !ctrl.TabStop, "retired expert control hidden: " + retired);
            }
            var tools = Field<DarkScrollPanel>("toolsScrollPanel");
            var cable = Field<DarkToggle>("cableAa");
            var awake = Field<DarkToggle>("padAwake");
            Check(cable.TabStop && awake.TabStop && cable.TabIndex < awake.TabIndex, "tools tab order");
            Check(awake.Left == cable.Left && awake.Top == Field<DarkToggle>("noMods").Top && awake.Top > cable.Bottom, "tools rows");
            Check(tools.ContentHeight <= 420, "streamlined tools panel height");
            foreach (var toggle in new[] { cable, awake, Field<DarkToggle>("retailGuards"), Field<DarkToggle>("noMods") })
            {
                Check(toggle.Parent == tools.ContentHost && toggle.Bottom <= tools.ContentHeight, "tools scroll bounds");
                foreach (Control other in tools.ContentHost.Controls)
                    if (other != toggle) Check(!toggle.Bounds.IntersectsWith(other.Bounds), "tools overlap " + other.Text);
            }
            // Verify zero overlap across every run panel, plus bilingual completeness.
            foreach (var panel in Field<Panel[]>("runPanels"))
            {
                var items = panel.Controls.Cast<Control>().Where(c => !(c is DarkScrollPanel)).ToArray();
                for (int i = 0; i < items.Length; i++)
                {
                    Check(panel.ClientRectangle.Contains(items[i].Bounds), "run tab bounds: " + items[i].Text);
                    if (english && !string.IsNullOrEmpty(items[i].Text))
                        Check(!items[i].Text.Any(ch => ch >= '\u4e00' && ch <= '\u9fff'), "untranslated EN control: " + items[i].Text);
                    for (int j = 0; j < i; j++)
                        Check(!items[i].Bounds.IntersectsWith(items[j].Bounds), "run tab overlap: " + items[i].Text + " / " + items[j].Text);
                }
            }
            if (english)
            {
                foreach (Control c in tools.ContentHost.Controls)
                    if (!string.IsNullOrEmpty(c.Text))
                        Check(!c.Text.Any(ch => ch >= '\u4e00' && ch <= '\u9fff'), "untranslated EN tool: " + c.Text);
            }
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

        static void CheckHardwareAdaptive(string root, string ini)
        {
            // 1. Live host detection + privacy-safe fingerprint (never leaks machine/user name).
            HardwareProfile live = HardwareInfo.DetectHardwareProfile();
            Check(live != null && live.LogicalThreads > 0 && live.RamGb > 0, "live hardware detection");
            Check(!string.IsNullOrEmpty(live.Fingerprint) && live.Fingerprint.Split('|').Length == 4, "fingerprint format");
            Check(live.Fingerprint.IndexOf(Environment.MachineName, StringComparison.OrdinalIgnoreCase) < 0, "fingerprint excludes machine name");
            if (!string.IsNullOrEmpty(Environment.UserName) && Environment.UserName.Length >= 3)
                Check(live.Fingerprint.IndexOf(Environment.UserName, StringComparison.OrdinalIgnoreCase) < 0, "fingerprint excludes user name");

            var desc = typeof(HardwareInfo).GetNestedType("DXGI_ADAPTER_DESC1", BindingFlags.NonPublic);
            Check(System.Runtime.InteropServices.Marshal.OffsetOf(desc, "Flags").ToInt32() == (IntPtr.Size == 8 ? 304 : 292),
                "DXGI LUID has DWORD alignment");
            Check(System.Runtime.InteropServices.Marshal.SizeOf(desc) == (IntPtr.Size == 8 ? 312 : 296), "DXGI native descriptor size");
            var untrusted = HardwareInfo.BuildHardwareProfile("raw serial", @"X:\private", 2, 4, false, 2, 0, 8, @"X:\user\serial", 2, 800, 600);
            Check(untrusted.Fingerprint == "Other-2C4T|8GB|Other-GPU-2GB|800x600", "identifiers are never copied into fingerprint");

            // 2. Discrete GPU priority over integrated GPU & software adapters.
            int rx7900 = HardwareInfo.ScoreGpuCandidate("AMD Radeon RX 7900 XT", 20UL << 30, 0x1002);
            int rtx4080 = HardwareInfo.ScoreGpuCandidate("NVIDIA GeForce RTX 4080", 16UL << 30, 0x10DE);
            int arcA770 = HardwareInfo.ScoreGpuCandidate("Intel(R) Arc(TM) A770 Graphics", 16UL << 30, 0x8086);
            int uhd770 = HardwareInfo.ScoreGpuCandidate("Intel(R) UHD Graphics 770", 128UL << 20, 0x8086);
            int apu = HardwareInfo.ScoreGpuCandidate("AMD Radeon(TM) Graphics", 512UL << 20, 0x1002);
            int msBasic = HardwareInfo.ScoreGpuCandidate("Microsoft Basic Render Driver", 0, 0);
            Check(rx7900 > uhd770 && rx7900 > apu && rtx4080 > uhd770 && arcA770 > uhd770 && msBasic <= -1000, "discrete GPU scoring");

            // 3. Decision rules across CPU / RAM / GPU / VRAM / Display tiers.
            var hybridRdna3 = HardwareInfo.BuildHardwareProfile("13th Gen Intel(R) Core(TM) i5-13600KF", "Intel", 14, 20, true, 6, 8,
                32, "AMD Radeon RX 7900 XT", 20, 3840, 2160);
            Check(hybridRdna3.Fingerprint == "Intel-14C20T-Hybrid|32GB|AMD-RDNA3-20GB|3840x2160", "hybrid RDNA3 fingerprint");
            var planRdna3 = HardwareAdaptiveAdvisor.BuildPlan(hybridRdna3, true, true);
            // Exact sorted output of the pre-Item-66 advisor (41 runtime and five picture values).
            const string expectedOptions =
                "alias_overlap_limit=default alias_tiled_amd=off amd_fast_fp=auto amd_plain_branches=on " +
                "async_gamesave=on clean_shadows=auto copy_enhanced_barrier=auto d3d12_dred=off " +
                "dlss_bias_mask=auto dlss_preset=auto driver_cache_warm=auto dstorage_priority=auto " +
                "dstorage_staging_mb=128 fg_backend=auto fsr_version=auto gi_reflect_fix=on " +
                "gpu_queue=single kept_mips_mb=2048 low_ram_guard=off mfg_unlocker=auto " +
                "native_fp16=auto neural_rendering=off opt_occlusion=auto pack_copies=off " +
                "place_values=off preload_threads=default rdna3_lod_crossfade=off rdna3_wire_no_conservative=auto " +
                "rdna_opt=on residency_alias_pool=off retire_hold_heaps=auto rt_compact_prebuilt=off " +
                "rt_stage_post_build=auto smh_opt=on sound_threads=on subrender_order=on " +
                "subrender_tls_cache=on tex_block_mb=default title_priority_max=off vram_reserve=auto " +
                "warm_compute=on";
            Check(string.Join(" ", planRdna3.Options.OrderBy(kv => kv.Key, StringComparer.Ordinal)
                .Select(kv => kv.Key + "=" + kv.Value)) == expectedOptions && planRdna3.RecommendedPicture.Count == 5
                && !hybridRdna3.IsUma && hybridRdna3.Tier == LowSpecTier.None, "unchanged 7900 XT plan");
            Check(planRdna3.ConsoleMode == "x" && planRdna3.RecommendedPresetId == "ps5", "RDNA3 20GB tier");
            Check(planRdna3.Options["title_priority_max"] == "off" && planRdna3.Options["preload_threads"] == "default", "hybrid CPU scheduling");
            Check(planRdna3.Options["kept_mips_mb"] == "2048" && planRdna3.Options["dstorage_staging_mb"] == "128", "32GB RAM tuning");
            Check(planRdna3.Options["rdna_opt"] == "on" && planRdna3.Options["smh_opt"] == "on"
                && planRdna3.Options["rdna3_wire_no_conservative"] == "auto" && planRdna3.Options["gpu_queue"] == "single"
                && planRdna3.Options["d3d12_dred"] == "off" && planRdna3.Options["neural_rendering"] == "off"
                && planRdna3.Options["place_values"] == "off", "RDNA3 safe adaptive switches");
            Check(planRdna3.RecommendedPicture["keep_graphics_pipelines"] == "default"
                && planRdna3.RecommendedPicture["upscaler"] == "fsr" && planRdna3.RecommendedPicture["upscaler_mode"] == "quality"
                && planRdna3.RecommendedPicture["frame_generator"] == "xess" && planRdna3.RecommendedPicture["frame_generation"] == "2x",
                "RDNA3 4K picture advice");

            var lowEndAmd = HardwareInfo.BuildHardwareProfile("AMD Ryzen 5 5600 6-Core Processor", "AMD", 6, 12, false, 6, 0,
                16, "AMD Radeon RX 6600", 8, 1920, 1080);
            Check(lowEndAmd.Fingerprint == "AMD-6C12T|16GB|AMD-RDNA2-8GB|1920x1080", "R5 5600 + 16GB + RX 6600 fingerprint");
            var planLow = HardwareAdaptiveAdvisor.BuildPlan(lowEndAmd, false, false);
            Check(planLow.ConsoleMode == "s" && planLow.RecommendedPresetId == "series-s", "8GB Series S tier");
            Check(planLow.Options["title_priority_max"] == "auto" && planLow.Options["dstorage_staging_mb"] == "64"
                && planLow.Options["kept_mips_mb"] == "default" && planLow.Options["low_ram_guard"] == "on"
                && planLow.Options["pack_copies"] == "on" && planLow.Options["residency_alias_pool"] == "on"
                && planLow.Options["tex_block_mb"] == "auto" && planLow.Options["alias_tiled_amd"] == "auto"
                && planLow.Options["rdna3_wire_no_conservative"] == "off", "6C/12T + 16GB + 8GB RDNA2 rules");

            var rdna4HighRam = HardwareInfo.BuildHardwareProfile("AMD Ryzen 7 7800X3D 8-Core Processor", "AMD", 8, 16, false, 8, 0,
                64, "AMD Radeon RX 9070 XT", 16, 2560, 1440);
            var planRdna4 = HardwareAdaptiveAdvisor.BuildPlan(rdna4HighRam, true, true);
            Check(planRdna4.Options["title_priority_max"] == "off" && planRdna4.Options["kept_mips_mb"] == "2048"
                && planRdna4.Options["rdna3_wire_no_conservative"] == "off" && planRdna4.Options["alias_tiled_amd"] == "off"
                && planRdna4.Options["tex_block_mb"] == "default" && planRdna4.RecommendedPicture["keep_graphics_pipelines"] == "on",
                "64GB + RDNA4 rules");

            var nvidia16 = HardwareInfo.BuildHardwareProfile("Intel(R) Core(TM) i7-10700K", "Intel", 8, 16, false, 8, 0,
                32, "NVIDIA GeForce RTX 4080", 16, 3840, 2160);
            var planNv = HardwareAdaptiveAdvisor.BuildPlan(nvidia16, false, false);
            Check(planNv.Options["gpu_queue"] == "default" && planNv.Options["rdna3_wire_no_conservative"] == "off"
                && planNv.Options["dlss_preset"] == "auto" && planNv.RecommendedPicture["upscaler"] == "dlss"
                && planNv.RecommendedPicture["frame_generator"] == "dlss", "NVIDIA rules");

            var intelArc = HardwareInfo.BuildHardwareProfile("Intel(R) Core(TM) i5-12400F", "Intel", 6, 12, false, 6, 0,
                16, "Intel(R) Arc(TM) A770 Graphics", 16, 2560, 1440);
            Check(intelArc.GpuArch == "Arc" && arcA770 > apu, "Intel Arc(TM) is not a generic Intel iGPU");
            var planArc = HardwareAdaptiveAdvisor.BuildPlan(intelArc, true, true);
            Check(planArc.Options["gpu_queue"] == "default" && planArc.Options["kept_mips_mb"] == "1024"
                && planArc.Options["dstorage_staging_mb"] == "64" && planArc.Options["title_priority_max"] == "auto"
                && planArc.RecommendedPicture["upscaler"] == "xess", "Intel Arc + 16GB RAM rules");

            // 4. Hidden retired options still round-trip untouched through options.ini.
            string savedIni = File.ReadAllText(ini);
            var stateXml = Field<System.Xml.Linq.XElement>("state");
            var prevOverride = Field<HardwareProfile>("hardwareProfileOverride");
            try
            {
                File.WriteAllText(ini, savedIni + Environment.NewLine + "sparse_retain = on" + Environment.NewLine
                    + "tree_trace = on" + Environment.NewLine + "rain_fix = off" + Environment.NewLine);
                Call("LoadAllSettings");
                var loadedHidden = Options();
                Check(loadedHidden["sparse_retain"] == "on" && loadedHidden["tree_trace"] == "on" && loadedHidden["rain_fix"] == "off",
                    "hidden options loaded from disk");
                Call("SaveAllSettings");
                var diskHidden = (Dictionary<string, string>)Call("ReadIniFlat", ini);
                Check(diskHidden["sparse_retain"] == "on" && diskHidden["tree_trace"] == "on" && diskHidden["rain_fix"] == "off",
                    "hidden options preserved on save");

                stateXml.SetAttributeValue("hardware_fingerprint", null);
                stateXml.SetAttributeValue("mode", "x");
                Call("ApplyOptionValues", new Dictionary<string,string> { {"low_ram_guard","off"}, {"dstorage_staging_mb","128"} }, false);
                Call("ClearUnsaved");
                var first = new Dictionary<string,string> { {"low_ram_guard","off"} };
                Check((bool)Call("EvaluateHardwareAutoAdapt", lowEndAmd, first, false) && Field<bool>("hasUnsavedChanges")
                    && Options()["low_ram_guard"] == "off" && Options()["dstorage_staging_mb"] == "64",
                    "first load protects explicitly configured defaults and marks missing-key changes");
                Call("RememberFolder", root);
                Check(stateXml.Attribute("hardware_fingerprint") == null && (string)stateXml.Attribute("mode") == "x",
                    "folder-only write cannot acknowledge pending hardware changes");

                // 5. Hardware-change automatic adaptation + opt-out switch + manual picture preservation.
                File.WriteAllText(ini, savedIni);
                Call("LoadAllSettings");
                var hwToggle = Field<DarkToggle>("hardwareAutoAdapt");
                Check(hwToggle.Checked, "hardwareAutoAdapt defaults on");
                Call("SetSettingComboValue", "resolution", "2560x1440");
                Call("SetSettingComboValue", "frame_generation", "2x");
                stateXml.SetAttributeValue("hardware_fingerprint", lowEndAmd.Fingerprint);
                typeof(MainWindow).GetField("hardwareProfileOverride", Flags).SetValue(window, lowEndAmd);
                Call("ApplyHardwareRuntimeRecommendations");
                Check(Options()["title_priority_max"] == "auto" && Options()["dstorage_staging_mb"] == "64"
                    && Field<DarkComboBox>("mode").SelectedIndex == 0, "seed low-end hardware state");
                Call("SaveAllSettings");
                Check((string)stateXml.Attribute("hardware_fingerprint") == lowEndAmd.Fingerprint
                    && (string)stateXml.Attribute("hardware_auto_adapt") == "true", "persist hardware attributes");

                // Simulate upgrading hardware from R5 5600 + 16 GB + RX 6600 -> i5-13600KF + 32 GB + RX 7900 XT.
                typeof(MainWindow).GetField("hardwareProfileOverride", Flags).SetValue(window, hybridRdna3);
                bool adapted = (bool)Call("EvaluateHardwareAutoAdapt", hybridRdna3, (Dictionary<string, string>)Call("ReadIniFlat", ini), false);
                Check(adapted && Field<bool>("hasUnsavedChanges"), "hardware change triggers auto-adapt");
                var adaptedOpts = Options();
                Check(adaptedOpts["title_priority_max"] == "off" && adaptedOpts["dstorage_staging_mb"] == "128"
                    && adaptedOpts["kept_mips_mb"] == "2048" && adaptedOpts["rdna3_wire_no_conservative"] == "auto"
                    && Field<DarkComboBox>("mode").SelectedIndex == 1, "hardware change applies new tier options");
                Check((string)Call("GetSettingValue", "resolution") == "2560x1440"
                    && (string)Call("GetSettingValue", "frame_generation") == "2x", "hardware auto-adapt preserves manual picture");
                Check(!string.IsNullOrEmpty(Field<string>("hardwareAdaptNotice")), "hardware adapt notice set");

                Call("SwitchUiLanguage", false, false);
                Check(Field<string>("hardwareAdaptNotice").Contains("硬件变更"), "localized hardware change");
                Call("SwitchUiLanguage", true, false);
                Check(Field<string>("hardwareAdaptNotice").Contains("Hardware change detected") &&
                    !Field<Label>("tipAdvisoryLabel").Text.Any(ch => ch >= 0x4e00 && ch <= 0x9fff), "refresh hardware banner in English");

                // When hardwareAutoAdapt is OFF, hardware changes must make zero edits.
                hwToggle.Checked = false;
                Call("ClearUnsaved");
                bool skipped = (bool)Call("EvaluateHardwareAutoAdapt", nvidia16, (Dictionary<string, string>)Call("ReadIniFlat", ini), false);
                Check(!skipped && !Field<bool>("hasUnsavedChanges") && Options()["gpu_queue"] == "single", "auto-adapt off respects manual config");
                typeof(MainWindow).GetField("hardwareProfileOverride", Flags).SetValue(window, nvidia16);
                hwToggle.Checked = true;
                Call("PersistState", root, true);
                Check((string)stateXml.Attribute("hardware_fingerprint") == lowEndAmd.Fingerprint,
                    "re-enabling cannot acknowledge an unevaluated machine");
                var partial = HardwareInfo.BuildHardwareProfile("CPU", "Intel", 8, 16, false, 8, 0,
                    32, "", 0, 1920, 1080);
                Check(!(bool)Call("EvaluateHardwareAutoAdapt", partial, first, false),
                    "incomplete hardware probe does not overwrite runtime settings");

                // 6. Preview & Apply Hardware Optimization dialog in ZH & EN + Undo.
                typeof(MainWindow).GetField("hardwareProfileOverride", Flags).SetValue(window, nvidia16);
                foreach (bool en in new[] { false, true })
                {
                    Call("SwitchUiLanguage", en, false);
                    var watched = new[] { ini, Field<string>("settingsIniPath"), Field<string>("statePath") };
                    var contents = watched.Select(File.ReadAllBytes).ToArray();
                    Review(() => Call("ShowHardwareOptimizePreview"), dlg =>
                    {
                        Check(dlg.Name == "HardwareAdaptReview", "hw adapt preview dialog");
                        var picToggle = (DarkToggle)dlg.Controls["IncludePictureAdvice"];
                        Check(!picToggle.Checked, "hw adapt picture opt-in defaults off");
                        dlg.CancelButton.PerformClick();
                    });
                    Check(Options()["gpu_queue"] == "single", "cancel hw adapt preview preserves state");
                    Check(watched.Select((file, index) => contents[index].SequenceEqual(File.ReadAllBytes(file))).All(same => same),
                        "cancel hw preview leaves options, game settings and launcher state byte-identical");
                }
                Review(() => Call("ShowHardwareOptimizePreview"), dlg =>
                {
                    ((Button)dlg.Controls["ApplyHardwareAdapt"]).PerformClick();
                });
                Check(Options()["gpu_queue"] == "default" && (string)Call("GetSettingValue", "resolution") == "2560x1440", "apply hw adapt preview");
                Call("UndoLastPreset");
                Check(Options()["gpu_queue"] == "single", "undo hw adapt preview");

                Call("ApplyOptionValues", new Dictionary<string,string> { {"xefg_mult","4"}, {"xefg_unlock","on"}, {"title_priority_max","off"} }, false);
                Call("SetSettingComboValue", "frame_generator", "fsr");
                Call("ApplyHardwarePlan", planRdna3, false);
                Check(Options()["xefg_mult"] == "4" && Options()["xefg_unlock"] == "on", "Xe options require explicit picture opt-in");
                Call("ApplyHardwarePlan", planRdna3, true);
                Check(Options()["xefg_mult"] == "2" && Options()["xefg_unlock"] == "off"
                    && (string)Call("GetSettingValue", "frame_generator") == "xess", "Xe recommended rate synchronizes both files");
                Call("ApplyOptionValues", new Dictionary<string,string> { {"title_priority_max","auto"} }, true);
                Call("UndoLastPreset");
                Check(Options()["xefg_mult"] == "4" && Options()["xefg_unlock"] == "on" && Options()["title_priority_max"] == "auto"
                    && (string)Call("GetSettingValue", "frame_generator") == "fsr", "undo restores Xe and preserves unrelated later edits");

                // 7. Legacy v1.0.2 PS5 preset local_shadow_quality=medium -> high recognized as legacy upgrade, not manual.
                Call("ApplyRenderPreset", "ps5", false);
                Call("SetSettingComboValue", "local_shadow_quality", "medium");
                Review(() => Call("ApplyRenderPreset", "ps5", true), dlg =>
                {
                    var row = Children(dlg).OfType<DarkToggle>().Single();
                    Check(row.Name == "local_shadow_quality" && !row.Checked, "legacy PS5 medium shadow upgrades cleanly");
                    AcceptPreset(dlg);
                });
                Check((string)Call("GetSettingValue", "local_shadow_quality") == "high", "upgraded PS5 local_shadow_quality=high");
            }
            finally
            {
                typeof(MainWindow).GetField("hardwareProfileOverride", Flags).SetValue(window, prevOverride);
                stateXml.SetAttributeValue("hardware_fingerprint", null);
                stateXml.SetAttributeValue("hardware_auto_adapt", "true");
                File.WriteAllText(ini, savedIni);
                Call("SwitchUiLanguage", false, false);
                Call("LoadAllSettings");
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
                "lighting_diag", "jitter_diag", "fsr_disable_custom", "near_texture_protect" };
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
            Check(!File.ReadAllText(ini).Contains("near_texture_protect"), "no synthesized texture override");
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

        static void CheckWindowBounds()
        {
            var screens = new[] { new Size(1280, 720), new Size(1280, 800), new Size(1920, 1080),
                new Size(1920, 1200), new Size(2560, 1440), new Size(2560, 1600), new Size(3840, 2160) };
            foreach (var screen in screens)
            {
                foreach (int dpi in new[] { 96, 120, 144, 168, 192 })
                {
                    float scale = dpi / 96f;
                    var area = new Rectangle(new Point(-screen.Width, 37), screen);
                    Rectangle bounds = MainWindow.ComputeAdaptiveWindowBounds(area, scale, Size.Empty);
                    Check(area.Contains(Rectangle.Inflate(bounds, 8, 8)), "safe margin " + screen + dpi);
                    Check(Math.Abs(bounds.Left - area.Left - (area.Right - bounds.Right)) <= 1 &&
                        Math.Abs(bounds.Top - area.Top - (area.Bottom - bounds.Bottom)) <= 1, "centered " + bounds);
                    if (screen.Width <= 1280 * scale)
                        Check(bounds.Width >= area.Width * .92 && bounds.Width <= area.Width * .98 &&
                            bounds.Height >= area.Height * .92 && bounds.Height <= area.Height * .98, "handheld coverage " + bounds);
                    Check(MainWindow.ComputeAdaptiveWindowBounds(area, scale, bounds.Size) == bounds, "restore " + bounds);
                    var capped = MainWindow.ComputeAdaptiveWindowBounds(area, scale, new Size(int.MaxValue, int.MaxValue));
                    Check(capped == area && capped.Contains(bounds), "manual cap at work area " + screen);
                    var edge = new Size(screen.Width - 3, screen.Height - 5);
                    Check(MainWindow.ComputeAdaptiveWindowBounds(area, scale, edge).Size == edge, "manual inset " + screen + dpi);
                    Check(MainWindow.ComputeAdaptiveWindowBounds(area, scale, new Size(-5, 2)) == bounds, "bad preference");
                    Check(capped.Contains(MainWindow.ComputeAdaptiveWindowBounds(area, scale, new Size(1, 1))), "minimum");
                    Console.WriteLine("Bounds {0}x{1} {2} {3}x{4}", screen.Width, screen.Height, dpi, bounds.Width, bounds.Height);
                }
            }
            var deck = new Rectangle(-1280, -800, 1280, 800);
            var from4K = MainWindow.ComputeAdaptiveWindowBounds(new Rectangle(0, 0, 3840, 2160), 2, Size.Empty);
            Check(MainWindow.ComputeAdaptiveWindowBounds(deck, 1, from4K.Size) == deck, "4K to Deck");
            Check(MainWindow.ComputeAdaptiveWindowBounds(Rectangle.Empty, float.NaN, Size.Empty).IsEmpty, "invalid work area");
        }

        static void CheckVisibleLayout(Control parent, bool english)
        {
            var children = parent.Controls.Cast<Control>().Where(c => c.Visible).ToArray();
            for (int i = 0; i < children.Length; i++)
            {
                Control c = children[i];
                string id = c.GetType().Name + " " + c.Text + " " + c.Bounds + " in " + parent.GetType().Name + parent.ClientSize;
                Check(c.Width > 0 && c.Height > 0, "empty " + id);
                var scroll = parent as DarkScrollPanel;
                // Only the virtual canvas may extend vertically beyond a viewport.
                if (scroll != null && scroll.ContentHost == c)
                    Check(c.Left == 0 && c.Right <= parent.ClientSize.Width && c.Top == -scroll.ScrollY &&
                        c.Bottom >= parent.ClientSize.Height, "scroll canvas " + id);
                else
                    Check(parent.ClientRectangle.Contains(c.Bounds), "overflow " + id);
                if (english) Check(!c.Text.Any(ch => ch >= '\u4e00' && ch <= '\u9fff'), "English leakage " + id);
                if (english && c is DarkComboBox)
                    foreach (var item in ((DarkComboBox)c).Items)
                        Check(!item.ToString().Any(ch => ch >= 0x4e00 && ch <= 0x9fff), "English option " + item);
                for (int j = 0; j < i; j++)
                    Check(!c.Bounds.IntersectsWith(children[j].Bounds), "overlap " + id + " vs " + children[j].Text + children[j].Bounds);
                CheckVisibleLayout(c, english);
            }
        }

        static void CheckReviewBounds(Form dlg, Rectangle area)
        {
            MainWindow.FitReview(dlg, area);
            dlg.PerformLayout();
            Check(area.Contains(Rectangle.Inflate(dlg.Bounds, 12, 12)), "dialog outside work area " + dlg.Name + dlg.Bounds);
            Check(dlg.CancelButton != null && ((Button)dlg.CancelButton).Visible && ((Button)dlg.CancelButton).Enabled, "cancel " + dlg.Name);
            var buttons = dlg.Controls.OfType<Button>().ToArray();
            Check(buttons.Length >= 2, "missing action " + dlg.Name);
            foreach (Button button in buttons)
            {
                Check(button.Visible && dlg.ClientRectangle.Contains(button.Bounds), "action bounds " + button.Text);
                foreach (Control c in dlg.Controls)
                    if (c != button && c.Visible) Check(!c.Bounds.IntersectsWith(button.Bounds), "action occluded " + button.Text);
            }
            dlg.CancelButton.PerformClick();
        }

        static void CheckHiddenRoundTrip(Panel hidden, string ini)
        {
            var original = File.ReadAllBytes(ini);
            try
            {
                Call("LoadAllSettings");
                var baseline = Options();
                foreach (var toggle in hidden.Controls.OfType<DarkToggle>()) toggle.Checked = !toggle.Checked;
                foreach (var combo in hidden.Controls.OfType<DarkComboBox>())
                    combo.SelectedIndex = combo.SelectedIndex == 0 ? 1 : 0;
                var margin = Field<DarkTextBox>("treeRequestMarginBox").Inner;
                margin.Text = margin.Text == "1.25" ? "1.5" : "1.25";
                var changed = Options().Where(kv => kv.Value != baseline[kv.Key]).ToArray();
                Check(changed.Length == hidden.Controls.Count, "change every hidden option " + changed.Length);
                Call("SaveAllSettings");
                var disk = (Dictionary<string, string>)Call("ReadIniFlat", ini);
                Call("LoadAllSettings");
                var loaded = Options();
                foreach (var kv in changed)
                    Check(disk[kv.Key] == kv.Value && loaded[kv.Key] == kv.Value, "hidden round trip " + kv.Key);
            }
            finally
            {
                File.WriteAllBytes(ini, original);
                Call("LoadAllSettings");
            }
        }

        static HardwareProfile TestHardware(string name, int mb, int ram, int cores, int threads, int width, int height)
        {
            return HardwareInfo.BuildHardwareProfile("CPU", "AMD", cores, threads, false, cores, 0, ram,
                name, (int)Math.Round(mb / 1024.0), width, height, null, (ulong)mb << 20);
        }

        static void CheckLowSpec(string root)
        {
            var high = HardwareInfo.BuildHardwareProfile("Core i5-13600KF", "Intel", 14, 20, true, 6, 8, 32,
                "AMD Radeon RX 7900 XT", 20, 3840, 2160);
            var deck = TestHardware("AMD Custom APU Steam Deck", 1024, 16, 4, 8, 1280, 800);
            const ulong deckDedicated = 999UL << 20;
            bool deckUma = HardwareInfo.IsIntegratedGpu("AMD 0932", deckDedicated, 0x1002, 0x1435);
            var deck0932 = HardwareInfo.BuildHardwareProfile("AMD 0932", "AMD", 4, 8, false, 4, 0, 15,
                "AMD 0932", 1, 1280, 800, deckUma, deckDedicated);
            var deckPlan = HardwareAdaptiveAdvisor.BuildPlan(deck0932, false, false);
            Check(deckUma && deck0932.Fingerprint.Contains("-UMA") && !deckPlan.Options.ContainsKey("stream_budget")
                && !deckPlan.Options.ContainsKey("card_budget") && !deckPlan.Options.ContainsKey("console_preset"),
                "1002:1435 on the new driver keeps title and DXGI budgets independent of its 999 MiB reservation");
            var ally = TestHardware("AMD Ryzen Z1 Extreme Radeon 780M", 4096, 16, 8, 16, 1920, 1080);
            var large = TestHardware("AMD Radeon 8060S", 4096, 64, 16, 32, 2560, 1440);
            var small = TestHardware("GeForce RTX 3050", 4096, 32, 8, 16, 1920, 1080);
            var rx = TestHardware("AMD Radeon RX 7600", 8192, 32, 8, 16, 1920, 1080);
            var cpu = TestHardware("RTX 3060", 12288, 16, 6, 12, 1920, 1080);
            var profiles = new Dictionary<HardwareProfile,LowSpecTier> {
                { high, LowSpecTier.None }, { deck, LowSpecTier.HandheldUma }, { ally, LowSpecTier.HandheldUma },
                { deck0932, LowSpecTier.HandheldUma }, { large, LowSpecTier.None }, { small, LowSpecTier.ExtremeVram },
                { TestHardware("GTX 1660", 5980, 32, 8, 16, 1920, 1080), LowSpecTier.ExtremeVram },
                { TestHardware("RTX", 6144, 32, 8, 16, 1920, 1080), LowSpecTier.ExtremeVram },
                { TestHardware("RTX", 6145, 32, 8, 16, 1920, 1080), LowSpecTier.BalancedLowVram },
                { rx, LowSpecTier.BalancedLowVram }, { cpu, LowSpecTier.LowRamOrWeakCpu },
                { TestHardware("RTX 4070", 12288, 32, 6, 12, 1920, 1080), LowSpecTier.LowRamOrWeakCpu },
                { TestHardware("RTX 4070", 12288, 16, 8, 16, 1920, 1080), LowSpecTier.LowRamOrWeakCpu },
                { TestHardware("Radeon 890M", 8192, 32, 8, 16, 1280, 800), LowSpecTier.HandheldUma },
                { TestHardware("Intel(R) Iris Xe Graphics", 128, 24, 8, 16, 1920, 1080), LowSpecTier.HandheldUma },
                { TestHardware("RX 6700", 10240, 32, 8, 16, 1920, 1080), LowSpecTier.None },
                { TestHardware("Unknown", 0, 32, 8, 16, 1920, 1080), LowSpecTier.None }
            };
            Check(HardwareInfo.IsIntegratedGpu("AMD", 4096UL << 20, 0x1002, 0x163f, 8UL << 30)
                && HardwareInfo.IsIntegratedGpu("AMD", 0, 0x1002, 0x1435)
                && HardwareInfo.IsIntegratedGpu("AMD", 128UL << 20, 0x1002, 0, 8UL << 30)
                && !HardwareInfo.IsIntegratedGpu("RX 7900 XT", 20UL << 30, 0x1002, 0, 16UL << 30)
                && HardwareInfo.ScoreGpuCandidate("RTX 3050", 4UL << 30) > HardwareInfo.ScoreGpuCandidate("AMD Radeon 8060S", 32UL << 30),
                "DXGI adapter identity, shared memory and discrete GPU priority");
            Check(large.IsUma && HardwareAdaptiveAdvisor.BuildPlan(large,true,true).Options["low_ram_guard"] == "off"
                && HardwareAdaptiveAdvisor.BuildPlan(large,true,true).RecommendedPicture["frame_generation"] == "off",
                "8060S reservation does not trigger discrete GPU policy");
            var field = typeof(MainWindow).GetField("hardwareProfileOverride", Flags);
            var old = field.GetValue(window);
            var state = Field<System.Xml.Linq.XElement>("state");
            var oldState = new System.Xml.Linq.XElement(state);
            var paths = new[] { Path.Combine(root,"options.ini"), Field<string>("settingsIniPath"), Field<string>("statePath") };
            var original = paths.Select(File.ReadAllBytes).ToArray();
            var toggle = Field<DarkToggle>("lowSpecToggle");
            var chip = Field<FilterChip[]>("runChips")[6];
            var panel = Field<Panel[]>("runPanels")[6];
            var diag = Field<DarkToggle>("diagnoseGpu");
            var expert = Field<DarkToggle>("runExpert");
            try
            {
                window.SwitchTab(0);
                expert.Checked = false;
                foreach (var pair in profiles)
                {
                    field.SetValue(window, pair.Key);
                    Call("SetLowSpecMode", "auto");
                    bool low = pair.Value != LowSpecTier.None;
                    Check(pair.Key.Tier == pair.Value && toggle.Checked == low && chip.Visible == low &&
                        panel.Visible == low, "automatic view " + pair.Key.ShortSummary());
                    var plan = HardwareAdaptiveAdvisor.BuildPlan(pair.Key,true,true);
                    if (!low) continue;
                    Check(plan.RecommendedPicture["frame_generation"] == "off" && plan.RecommendedPicture["frame_rate"] == "30"
                        && !plan.RecommendedPicture.ContainsKey("resolution") && !plan.Reasons.Any(reason => reason.Contains("2×") || reason.Contains("2x")),
                        "safe picture advice " + pair.Key.ShortSummary());
                    if (pair.Value != LowSpecTier.LowRamOrWeakCpu)
                        Check(plan.ConsoleMode == "s" && plan.Options["rt_reflections"] == "off" && plan.Options["rt_lighting"] == "off"
                            && plan.Options["rt_shadows"] == "off", "low GPU RT safety");
                    Check(Field<List<Control>>("lowAmdControls").All(c => c.Visible == (pair.Key.IsAmdGpu && !pair.Key.IsUma)), "AMD options");
                }
                Check(!diag.Checked && diag.Visible && Field<Control>("zipLogsBtn").Visible, "visible, opt-in diagnostics");
                var before = Options();
                diag.Checked = true;
                expert.Checked = true;
                var armed = Options();
                Check(diag.Visible && diag.Checked && before.All(kv => armed[kv.Key] == kv.Value), "one shot leaves permanent flags alone");
                expert.Checked = diag.Checked = false;
                field.SetValue(window, high);
                Call("SetLowSpecMode", "invalid");
                Check(Field<string>("lowSpecMode") == "auto" && !toggle.Checked && !chip.Visible && !panel.Visible, "high default");
                toggle.Checked = true;
                Call("PersistState", root, true);
                Call("LoadAllSettings");
                Check(toggle.Checked && chip.Visible && (string)System.Xml.Linq.XElement.Load(paths[2]).Attribute("low_spec_mode") == "on", "force on");
                field.SetValue(window, deck);
                toggle.Checked = false;
                Call("PersistState", root, true);
                Call("LoadAllSettings");
                Check(!toggle.Checked && !chip.Visible && (string)System.Xml.Linq.XElement.Load(paths[2]).Attribute("low_spec_mode") == "off", "force off");
                field.SetValue(window, rx);
                Call("SetLowSpecMode", "auto");
                Call("PersistState", root, true);
                Check((string)System.Xml.Linq.XElement.Load(paths[2]).Attribute("low_spec_mode") == "auto", "auto persisted");
                foreach (var mirror in panel.Controls.OfType<DarkToggle>().Where(c => c.Tag is DarkToggle))
                {
                    var originalToggle = (DarkToggle)mirror.Tag;
                    bool initial = originalToggle.Checked;
                    mirror.Checked = !initial;
                    Check(originalToggle.Checked != initial, "low toggle to expert " + mirror.Text);
                    originalToggle.Checked = initial;
                    Check(mirror.Checked == initial, "expert toggle to low " + mirror.Text);
                }
                foreach (var mirror in panel.Controls.OfType<DarkComboBox>().Where(c => c.Tag is DarkComboBox))
                {
                    var originalCombo = (DarkComboBox)mirror.Tag;
                    int initial = originalCombo.SelectedIndex;
                    mirror.SelectedIndex = initial == 0 ? 1 : 0;
                    Check(originalCombo.SelectedIndex == mirror.SelectedIndex && originalCombo.SelectedIndex != initial, "low combo to expert");
                    originalCombo.SelectedIndex = initial;
                    Check(mirror.SelectedIndex == initial, "expert combo to low");
                }
                var source = Field<DarkComboBox>("threads");
                var view = panel.Controls.OfType<DarkComboBox>().Single(c => c.Tag == source);
                view.SelectedItem = "3";
                Check(Options()["preload_threads"] == "3", "threads low to expert");
                source.SelectedItem = "32";
                Check((string)view.SelectedItem == "32", "threads expert to low");
                foreach (string bad in new[] { "0", "33", "-1", "1.5" })
                    Check(!(bool)Call("IsValidOptionValue", "preload_threads", bad), "invalid threads " + bad);
                var near = Field<DarkToggle>("nearTextureProtect");
                near.Checked = false;
                Import("[options]", "near_texture_protect = \"on\"", "preload_threads = \"3\"", "texevents_soft_mb = \"128\"");
                Check(near.Checked && Options()["near_texture_protect"] == "on" && (string)view.SelectedItem == "3" &&
                    Field<DarkComboBox>("uploadLimit").SelectedIndex == 0, "low-spec import");
                Call("SaveAllSettings");
                near.Checked = false;
                Call("LoadAllSettings");
                Check(near.Checked && Options()["near_texture_protect"] == "on", "near protection persisted");
                Import("[options]", "near_texture_protect = \"invalid\"");
                Check(near.Checked && Options()["near_texture_protect"] == "on", "invalid near protection import rejected");
                near.Checked = false;
                Call("SaveAllSettings");
                Call("LoadAllSettings");
                Check(!near.Checked && Options()["near_texture_protect"] == "off", "off persisted");

                Call("SetSettingComboValue", "resolution", "2560x1440");
                Call("SetSettingComboValue", "frame_generation", "2x");
                Call("SetSettingComboValue", "frame_rate", "60");
                var buttons = panel.Controls.OfType<Button>().Where(b => b.Name.StartsWith("LowSpec")).ToList();
                Check(buttons.Count == 4, "all low presets");
                foreach (bool english in new[] { false, true })
                {
                    Call("SwitchUiLanguage", english, false);
                    foreach (Button button in buttons)
                    {
                        var disk = paths.Select(File.ReadAllBytes).ToArray();
                        before = Options();
                        Review(button.PerformClick, dlg => {
                            Check(dlg.Text == button.Text && ((DarkToggle)dlg.Controls["IncludePictureAdvice"]).Checked, "low preview");
                            CheckVisibleLayout(dlg, english);
                            CheckReviewBounds(dlg, new Rectangle(0, 0, 992, 560));
                        });
                        var cancelled = Options();
                        Check(paths.Select((file,i) => disk[i].SequenceEqual(File.ReadAllBytes(file))).All(ok => ok)
                            && before.All(kv => cancelled[kv.Key] == kv.Value) && Field<object>("lastPresetSnapshot") == null, "cancel untouched");
                        Review(button.PerformClick, dlg => ((Button)dlg.Controls["ApplyHardwareAdapt"]).PerformClick());
                        Check((string)Call("GetSettingValue","resolution") == "2560x1440"
                            && (string)Call("GetSettingValue","frame_generation") == "off"
                            && (string)Call("GetSettingValue","frame_rate") == "30", "low preset preserves resolution");
                        Check(button.Name.EndsWith("LowRamOrWeakCpu") ? Options()["low_ram_guard"] == "on" :
                            Options()["console_preset"] == "series-s" && Options()["rt_shadows"] == "off", "low preset runtime");
                        Call("UndoLastPreset");
                        var after = Options();
                        Check(before.All(kv => after[kv.Key] == kv.Value) && (string)Call("GetSettingValue","frame_generation") == "2x"
                            && (string)Call("GetSettingValue","frame_rate") == "60", "low undo " + button.Name);
                    }
                }
            }
            finally
            {
                field.SetValue(window, old);
                state.ReplaceAttributes(oldState.Attributes());
                for (int i=0; i<paths.Length; i++) File.WriteAllBytes(paths[i],original[i]);
                Call("SwitchUiLanguage", false, false);
                Call("LoadAllSettings");
            }
            Console.WriteLine("Low-Spec: {0} profiles, 4 quick picks in both languages", profiles.Count);
        }

        // Windows limits top-level tracking to the physical desktop. A private 1440p
        // desktop still needs to exercise a real 3840x2160 client layout.
        sealed class TestWindowLimits : NativeWindow, IDisposable
        {
            [DllImport("user32.dll")]
            static extern bool SetWindowPos(IntPtr handle, IntPtr after, int x, int y, int w, int h, uint flags);
            public void Resize(Size size)
            {
                if (!SetWindowPos(Handle, IntPtr.Zero, 0, 0, size.Width, size.Height, 0x16))
                    throw new InvalidOperationException("Private desktop resize failed");
            }

            public TestWindowLimits(Form form) { AssignHandle(form.Handle); }
            public void Dispose() { ReleaseHandle(); }
            protected override void WndProc(ref Message m)
            {
                base.WndProc(ref m);
                if (m.Msg == 0x24) // WM_GETMINMAXINFO, ptMaxTrackSize
                {
                    Marshal.WriteInt32(m.LParam, 32, 8192);
                    Marshal.WriteInt32(m.LParam, 36, 8192);
                }
            }
        }

        static MainWindow OpenWindow(float scale)
        {
            window = (MainWindow)Activator.CreateInstance(typeof(MainWindow), true);
            typeof(MainWindow).GetField("dependencyCheckStarted", Flags).SetValue(window, true);
            if (scale > 0)
            {
                // Exercise the launcher's DPI calculation without changing the host desktop.
                typeof(MainWindow).GetField("uiScale", Flags).SetValue(window, scale);
                Call("RestoreWindow");
            }
            window.Show();
            Application.DoEvents();
            return window;
        }

        [DllImport("user32.dll")]
        static extern IntPtr SendMessage(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam);

        static void ResizeAndEnd(Size size)
        {
            SendMessage(window.Handle, 0x0231, IntPtr.Zero, IntPtr.Zero); // WM_ENTERSIZEMOVE
            window.Bounds = new Rectangle(Screen.FromControl(window).WorkingArea.Location, size);
            SendMessage(window.Handle, 0x0232, IntPtr.Zero, IntPtr.Zero); // WM_EXITSIZEMOVE
            Application.DoEvents();
            Check(window.Size == size, "manual resize " + size);
        }

        static void CheckWindowMemory(string ini)
        {
            string path = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "launcher-settings.xml");
            Check(!File.Exists(path), "fresh private settings");
            byte[] before = File.ReadAllBytes(ini);
            const string legacy = "<launcher game='old' ui_lang='en' preset='ps5' hardware_auto_adapt='false' " +
                "hardware_fingerprint='GPU' low_spec_mode='off' extra='keep'><profile id='amd123' game='old'/></launcher>";
            using (OpenWindow(0))
            {
                Check(Field<string>("statePath") == path, "assembly-local settings");
                var area = Screen.FromControl(window).WorkingArea;
                Check(window.Bounds == MainWindow.ComputeAdaptiveWindowBounds(area, Field<float>("uiScale"), Size.Empty),
                    "first shown automatic bounds");
                window.Close();
                Check(!File.Exists(path), "startup resize must not pin automatic bounds");
            }
            using (OpenWindow(0))
            {
                Size resized = window.MinimumSize;
                window.Size = resized; // No ResizeEnd: closing still captures the latest outer size.
                window.Close();
                Check(File.Exists(path) && (int?)XElement.Load(path).Attribute("window_width") == resized.Width
                    && (int?)XElement.Load(path).Attribute("window_height") == resized.Height, "close-only creates window settings");
            }
            foreach (int dpi in new[] { 96, 120, 144, 168, 192 })
            {
                float scale = dpi / 96f;
                File.WriteAllText(path, legacy);
                Size manual;
                using (OpenWindow(scale))
                {
                    var area = Screen.FromControl(window).WorkingArea;
                    Check(window.Bounds == MainWindow.ComputeAdaptiveWindowBounds(area, scale, Size.Empty), "legacy auto " + dpi);
                    manual = new Size(area.Width - 7, area.Height - 9);
                    ResizeAndEnd(manual);
                    Check(!Field<bool>("hasUnsavedChanges"), "resize must not dirty game settings");
                    // An unrelated edit after startup must survive a close without Save.
                    File.WriteAllText(path, legacy.Replace("keep", "new"));
                    SendMessage(window.Handle, 0x0112, (IntPtr)0xF060, IntPtr.Zero); // WM_SYSCOMMAND / SC_CLOSE
                    Check(window.IsDisposed, "close via title bar");
                }
                var saved = XElement.Load(path);
                Check((int?)saved.Attribute("window_width") == manual.Width && (int?)saved.Attribute("window_height") == manual.Height
                    && (bool?)saved.Attribute("window_maximized") == false, "close-only size " + dpi);
                saved.Attributes().Where(a => a.Name.LocalName.StartsWith("window_", StringComparison.Ordinal)).Remove();
                Check(XNode.DeepEquals(saved, XElement.Parse(legacy.Replace("keep", "new"))), "preserve launcher keys and profiles");
                byte[] stable = File.ReadAllBytes(path);
                for (int pass = 0; pass < 2; pass++)
                    using (OpenWindow(scale))
                    {
                        Check(window.Size == manual && window.WindowState == FormWindowState.Normal, "reopen " + dpi + "/" + pass);
                        window.Close();
                        Check(stable.SequenceEqual(File.ReadAllBytes(path)), "no re-save drift " + dpi);
                    }
                Console.WriteLine("PASS close-only resize + two reopens (injected {0} DPI): {1}", dpi, manual);
            }

            File.WriteAllText(path, legacy);
            Size normal;
            using (OpenWindow(0))
            {
                normal = window.MinimumSize;
                ResizeAndEnd(normal);
                FormClosingEventHandler cancel = (s, e) => e.Cancel = true;
                window.FormClosing += cancel;
                window.Close();
                Check(!window.IsDisposed && File.ReadAllText(path) == legacy, "canceled close");
                window.FormClosing -= cancel;
                window.WindowState = FormWindowState.Maximized;
                Application.DoEvents();
                Check(window.RestoreBounds.Size == normal, "normal restore bounds");
                window.Close();
            }
            using (OpenWindow(0))
            {
                Check(window.WindowState == FormWindowState.Maximized, "close-only reopen maximized");
                window.WindowState = FormWindowState.Normal;
                Application.DoEvents();
                Check(window.Size == normal, "maximize did not replace manual size");
                window.Close();
            }
            using (OpenWindow(0))
            {
                Check(window.WindowState == FormWindowState.Normal && window.Size == normal, "return to normal");
                window.Close();
            }
            const string huge = "<launcher window_width='9000' window_height='7000' />";
            File.WriteAllText(path, huge);
            using (OpenWindow(0))
            {
                Check(window.Bounds == Screen.FromControl(window).WorkingArea, "temporary clamp");
                Call("PersistState", "fixture", false);
                var clamped = XElement.Load(path);
                Check((int)clamped.Attribute("window_width") == 9000 && (int)clamped.Attribute("window_height") == 7000,
                    "saving another setting must keep unclamped preference");
                byte[] stable = File.ReadAllBytes(path);
                window.Close();
                Check(stable.SequenceEqual(File.ReadAllBytes(path)), "preserve original size across a smaller display");
            }
            File.WriteAllText(path, legacy);
            using (OpenWindow(0))
            {
                ResizeAndEnd(window.MinimumSize);
                using (File.Open(path, FileMode.Open, FileAccess.ReadWrite, FileShare.None)) window.Close();
                Check(window.IsDisposed && File.ReadAllText(path) == legacy, "locked settings protected");
            }
            foreach (string content in new[] { legacy, "<launcher broken" })
            {
                File.WriteAllText(path, content);
                using (OpenWindow(0))
                {
                    ResizeAndEnd(window.MinimumSize);
                    if (content == legacy) File.SetAttributes(path, FileAttributes.ReadOnly);
                    try { window.Close(); }
                    finally { File.SetAttributes(path, FileAttributes.Normal); }
                    Check(window.IsDisposed && File.ReadAllText(path) == content, "read-only or malformed state protected");
                }
            }
            Check(before.SequenceEqual(File.ReadAllBytes(ini)), "close-only must not save options");
            File.Delete(path);
            window = null;
            Console.WriteLine("PASS automatic, legacy XML merge, cancel, maximize, clamp and protected settings");
        }

        static void CheckResponsiveLayout(string root)
        {
            CheckWindowBounds();
            Check(window.FormBorderStyle == FormBorderStyle.Sizable && window.MaximizeBox && window.MinimizeBox &&
                window.SizeGripStyle == SizeGripStyle.Auto, "resizable frame");
            // The isolated launcher has no DLL payload. Suppress the unrelated download prompt.
            typeof(MainWindow).GetField("dependencyCheckStarted", Flags).SetValue(window, true);
            window.Show();
            Application.DoEvents();
            CheckLowSpec(root);
            var hidden = Field<Panel>("hiddenOptionHost");
            var expert = Field<DarkToggle>("runExpert");
            var chips = Field<FilterChip[]>("runChips");
            var scroll = Field<DarkScrollPanel>("runScroll");
            var screen = Screen.FromControl(window).WorkingArea;
            Check(screen.Contains(window.Bounds) && screen.Width >= window.MinimumSize.Width &&
                screen.Height >= window.MinimumSize.Height, "initial position and minimum size");
            Console.WriteLine("Desktop {0} DPI scale {1} hidden {2}", screen, Field<float>("uiScale"), hidden.Controls.Count);
            var extra = new[] { "dlssPreset", "dlssBiasMask", "mfgUnlocker" }.Count(name => Field<Control>(name).Parent == hidden);
            Check(hidden.Controls.OfType<DarkToggle>().Count() == 31 && hidden.Controls.OfType<DarkComboBox>().Count() == 18 + extra &&
                Field<DarkTextBox>("treeRequestMarginBox").Parent == hidden, "retired options " + hidden.Controls.Count);
            var before = Options();
            var sizes = new[] { new Size(992, 560), new Size(1920, 1080), new Size(2560, 1440), new Size(3840, 2160),
                new Size(1280, 800), new Size(1280, 720), window.MinimumSize, new Size(1196, 650),
                MainWindow.ComputeAdaptiveWindowBounds(new Rectangle(0, 0, 1280, 720), 1, Size.Empty).Size,
                MainWindow.ComputeAdaptiveWindowBounds(new Rectangle(0, 0, 1920, 1080), 1, Size.Empty).Size,
                MainWindow.ComputeAdaptiveWindowBounds(new Rectangle(0, 0, 2560, 1440), 1, Size.Empty).Size,
                MainWindow.ComputeAdaptiveWindowBounds(new Rectangle(0, 0, 3840, 2160), 1, Size.Empty).Size,
                Size.Empty };
            foreach (bool english in new[] { false, true })
            {
                Call("SwitchUiLanguage", english, false);
                foreach (Size size in sizes)
                {
                    window.WindowState = size.IsEmpty ? FormWindowState.Maximized : FormWindowState.Normal;
                    if (!size.IsEmpty)
                    {
                        if (size.Width > SystemInformation.MaxWindowTrackSize.Width || size.Height > SystemInformation.MaxWindowTrackSize.Height)
                        {
                            using (var limits = new TestWindowLimits(window)) limits.Resize(size);
                        }
                        else window.Size = size;
                    }
                    Application.DoEvents();
                    Console.WriteLine("Window {0} actual {1} {2}", size, window.Bounds, window.WindowState);
                    Check(size.IsEmpty ? window.WindowState == FormWindowState.Maximized : window.Size == size, "resize " + size);
                    window.SwitchTab(0);
                    foreach (bool low in new[] { false, true })
                    foreach (bool advanced in new[] { false, true })
                    {
                        Call("SetLowSpecMode", low ? "on" : "off");
                        expert.Checked = advanced;
                        Check(chips.Count(c => c.Visible) == (advanced ? 6 : 2) + (low ? 1 : 0) && chips[6].Visible == low, "visible tabs");
                        foreach (var chip in chips.Where(c => c.Visible))
                        {
                            typeof(Control).GetMethod("OnClick", Flags).Invoke(chip, new object[] { EventArgs.Empty });
                            window.PerformLayout();
                            Check(chip.Selected && TextRenderer.MeasureText(chip.Text, chip.Font).Width <= chip.Width, "tab " + chip.Text);
                            foreach (var toggle in new[] { expert, Field<DarkToggle>("hardwareAutoAdapt"), Field<DarkToggle>("lowSpecToggle"), Field<DarkToggle>("diagnoseGpu") })
                                Check(TextRenderer.MeasureText(toggle.Text, toggle.Font).Width + 47 * Field<float>("uiScale") <= toggle.Width, "toggle " + toggle.Text);
                            CheckVisibleLayout(window, english);
                            var heading = Field<Label>("headerTitle");
                            Check(TextRenderer.MeasureText(heading.Text, heading.Font).Width <= heading.Width, "header " + heading.Text);
                            if (chip == chips[6])
                            {
                                foreach (Control control in Field<Panel[]>("runPanels")[6].Controls)
                                {
                                    if (!control.Visible || string.IsNullOrEmpty(control.Text)) continue;
                                    var required = TextRenderer.MeasureText(control.Text, control.Font);
                                    Check(required.Width + (control is DarkToggle ? 47 : 0) <= control.Width,
                                        "Low-Spec width " + control.Text + " " + required.Width + "/" + control.Width);
                                }
                            }
                            foreach (string name in new[] { "start", "save", "undoPresetBtn", "runExpert", "hardwareAutoAdapt", "langToggleBtn" })
                            {
                                var control = Field<Control>(name);
                                Check(control.Visible && window.ClientRectangle.Contains(window.RectangleToClient(
                                    control.RectangleToScreen(control.ClientRectangle))), "pinned " + name);
                            }
                            Check(!hidden.Visible && !hidden.TabStop && hidden.Controls.Cast<Control>().All(c => !c.Visible && !c.TabStop), "legacy visibility");
                            scroll.ScrollY = int.MaxValue;
                            Check(scroll.ScrollY == scroll.MaxScrollY && scroll.ContentHost.Bottom == scroll.ClientSize.Height, "bottom reachable");
                            Check(scroll.ContentHost.Controls.Cast<Control>().Where(c => c.Visible).Max(c => c.Bottom)
                                <= scroll.ScrollY + scroll.ClientSize.Height, "last control reachable");
                            scroll.ScrollToTop();
                        }
                    }
                    var reviewArea = size.IsEmpty ? screen : new Rectangle(Point.Empty, size);
                    foreach (Button pick in Field<Panel[]>("runPanels")[6].Controls.OfType<Button>()
                        .Where(b => b.Name.StartsWith("LowSpec")))
                    {
                        Review(pick.PerformClick, dlg => {
                            CheckVisibleLayout(dlg, english);
                            CheckReviewBounds(dlg, reviewArea);
                        });
                    }
                    foreach (var preference in new[] { "on", "off" })
                    {
                        Call("SetLowSpecMode", preference);
                        for (int i = 1; i <= 3; i++)
                        {
                            window.SwitchTab(i);
                            window.PerformLayout();
                            CheckVisibleLayout(window, english);
                            var heading = Field<Label>("headerTitle");
                            Check(TextRenderer.MeasureText(heading.Text, heading.Font).Width <= heading.Width, "page title " + heading.Text);
                        }
                        window.SwitchTab(0);
                    }
                    Review(() => Call("ShowHardwareOptimizePreview"), dlg => CheckReviewBounds(dlg, reviewArea));
                }
                // Ally at 150%: exercise the actual run-page geometry at the scaled screen bounds.
                window.WindowState = FormWindowState.Normal;
                window.Size = new Size(1920, 1080);
                var scaleField = typeof(MainWindow).GetField("uiScale", Flags);
                float actualScale = Field<float>("uiScale");
                try
                {
                    scaleField.SetValue(window, 1.5f);
                    foreach (bool enabled in new[] { false, true })
                    {
                        Call("SetLowSpecMode", enabled ? "on" : "off");
                        Call("ReflowWorkspace");
                        CheckVisibleLayout(Field<Panel[]>("tabPages")[0], english);
                        CheckVisibleLayout(Field<Panel>("header"), english);
                        CheckVisibleLayout(Field<Panel>("footer"), english);
                    }
                }
                finally
                {
                    scaleField.SetValue(window, actualScale);
                    Call("SetLowSpecMode", "off");
                    window.WindowState = FormWindowState.Maximized;
                    Application.DoEvents();
                }
                foreach (int height in new[] { 800, 720, 480 })
                {
                    var area = new Rectangle(0, 0, 1280, height);
                    Review(() => Call("ShowHardwareOptimizePreview"), dlg => CheckReviewBounds(dlg, area));
                    Review(() => Call("ShowHardwareReport", "", 0), dlg => CheckReviewBounds(dlg, area));
                    string target = Options()["console_preset"] == "ps5" ? "series-s" : "ps5";
                    Review(() => Call("ApplyRenderPreset", target, true), dlg => CheckReviewBounds(dlg, area));
                }
            }
            Call("SetLowSpecMode", "auto");
            Call("PersistState", root, false);
            var saved = System.Xml.Linq.XElement.Load(Field<string>("statePath"));
            Check((bool)saved.Attribute("window_maximized") && (int)saved.Attribute("window_width") == window.RestoreBounds.Width &&
                (int)saved.Attribute("window_height") == window.RestoreBounds.Height, "save restore bounds when maximized");
            using (var reopened = (MainWindow)Activator.CreateInstance(typeof(MainWindow), true))
            {
                typeof(MainWindow).GetField("dependencyCheckStarted", Flags).SetValue(reopened, true);
                reopened.Show();
                Application.DoEvents();
                Check(reopened.WindowState == FormWindowState.Maximized, "reopen maximized");
                reopened.WindowState = FormWindowState.Normal;
                Application.DoEvents();
                Check(Screen.FromControl(reopened).WorkingArea.Contains(reopened.Bounds), "safe restore after maximize");
            }
            window.WindowState = FormWindowState.Normal;
            Application.DoEvents();
            window.Size = window.MinimumSize;
            Call("PersistState", root, false);
            saved = System.Xml.Linq.XElement.Load(Field<string>("statePath"));
            Check(!(bool)saved.Attribute("window_maximized") && (int)saved.Attribute("window_width") == window.Width &&
                (int)saved.Attribute("window_height") == window.Height, "save resized window");
            using (var reopened = (MainWindow)Activator.CreateInstance(typeof(MainWindow), true))
                Check(reopened.Size == window.Size && reopened.WindowState == FormWindowState.Normal, "reopen normal");
            var after = Options();
            Check(before.All(kv => after.ContainsKey(kv.Key) && after[kv.Key] == kv.Value), "resize must preserve all options");
            window.Hide();
            CheckHiddenRoundTrip(hidden, Path.Combine(root, "options.ini"));
        }

        [DllImport("user32.dll")] static extern IntPtr GetThreadDesktop(uint id);
        [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        static extern bool GetUserObjectInformation(IntPtr desktop, int index, StringBuilder name, int size, out int needed);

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

            var name = new StringBuilder(128);
            int needed;
            if (!GetUserObjectInformation(GetThreadDesktop(GetCurrentThreadId()), 2, name, 256, out needed)
                || !System.Text.RegularExpressions.Regex.IsMatch(name.ToString(), "^CinderTest[a-f0-9]{32}$"))
                throw new InvalidOperationException("Run via Test-Wave6.ps1 on a private desktop");
            Application.SetUnhandledExceptionMode(UnhandledExceptionMode.ThrowException);
            return RunTests(args);
        }

        static int RunTests(string[] args)
        {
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
                Check(defaults.Count == 154 && defaults["pad_disconnect"] == "grace" && !defaults.ContainsKey("drop_pause"), "INI key count");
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
                foreach (string marker in new[] { "#", ";" })
                {
                    string xe = Path.Combine(root, "xe.ini");
                    File.WriteAllText(xe, "\uFEFF\tXeFg_Mult = 4\t " + marker + " note\r\nxefg_unlock = off\r\nxefg_pacing = on\r\n");
                    Check(((Dictionary<string,string>)Call("ReadIniFlat", xe))["xefg_mult"] == "4", "F10 Xe import " + marker);
                    Call("WriteFlatIni", xe, new Dictionary<string, string> { { "xefg_mult", "2" } });
                    var read = (Dictionary<string,string>)Call("ReadIniFlat", xe);
                    Check(read["xefg_mult"] == "2" && read["xefg_unlock"] == "off" && read["xefg_pacing"] == "on"
                        && File.ReadAllText(xe).Contains(marker + " note"), "F10 Xe roundtrip " + marker);
                }
                CheckWindowMemory(ini);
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
                    foreach (bool awake in new[] { true, false })
                    {
                        Field<DarkToggle>("padAwake").Checked = awake;
                        Field<DarkToggle>("cableAa").Checked = !awake;
                        Call("SaveAllSettings");
                        var toolsDisk = (Dictionary<string, string>)Call("ReadIniFlat", ini);
                        Check(toolsDisk["pad_awake"] == (awake ? "on" : "off") && toolsDisk["cable_aa"] == (awake ? "off" : "on"), "independent tools save");
                    }
                    Field<DarkToggle>("cableAa").Checked = false;
                    Call("SaveAllSettings");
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
                    Check((string)Call("ChooseDisplayResolution", new Size(1280, 800)) == "1280x800", "Deck native 16:10");
                    Check((string)Call("ChooseDisplayResolution", new Size(3440, 1440)) == "3440x1440", "ultrawide");
                    Check((string)Call("ChooseDisplayResolution", new Size(1366, 768)) == "1280x720", "unsupported size");
                    Check((string)Call("ChooseDisplayResolution", Size.Empty) == "default", "unavailable display");
                    Call("EnsureTabBuilt", 1);
                    Call("EnsureTabBuilt", 2);
                    CheckObservedDefaults(root);
                    CheckDefaultLabels();
                    CheckGraphicsAdvice(root);
                    CheckConsolePresets();
                    CheckPresetReviews();
                    CheckLegacyDisk(root);
                    CheckHardwareAdaptive(root, ini);
                    CheckResponsiveLayout(root);
                    Call("SetSettingComboValue", "frame_generator", "xess");
                    Call("SetSettingComboValue", "frame_generation", "4x");
                    Check(Options()["xefg_mult"] == "4" && Options()["xefg_unlock"] == "off", "Xe rate without patch");
                    Field<DarkToggle>("xefgUnlock").Checked = true;
                    Field<DarkComboBox>("xefgMult").SelectedIndex = 3;
                    Check((string)Call("GetSettingValue", "frame_generation") == "6x" && Options()["xefg_unlock"] == "off", "Xe rate resets permission");
                    Call("SetSettingComboValue", "frame_generation", "5x");
                    Check(Options()["xefg_mult"] == "2", "unsupported Xe rate");
                    Call("SetSettingComboValue", "frame_generation", "off");
                    Field<DarkComboBox>("xefgMult").SelectedIndex = 1;
                    Check((string)Call("GetSettingValue", "frame_generation") == "off", "Xe off stays off");
                    Call("SetSettingComboValue", "frame_generator", "mvfg");
                    Call("SetSettingComboValue", "frame_generation", "4x");
                    Check(Options()["xefg_mult"] == "3", "MVFG independent");
                    Call("LoadSettingsFrom", new Dictionary<string, string>());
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
