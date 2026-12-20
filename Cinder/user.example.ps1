# Your own launch settings. COPY this file to user.ps1 (same folder, beside options.ini) and edit the copy.
#
# The launcher (bin\launch.ps1, called by the main launcher) reads user.ps1 at each start, after
# its own settings and just before the game starts, so what you set here wins. No zip contains user.ps1, so
# an update never replaces it. Do NOT put your lines in bin\launch.ps1: every update replaces that file.
#
# A line that starts with # does nothing: take the # away to switch the line on. This is PowerShell: values go
# in 'single quotes'. $here is the Cinder folder and $bin its bin folder. If a line here is wrong, the launcher
# prints the mistake and starts the game all the same. Do not use "exit" here: it would end the launcher.
# Only a variable name and a value each time? user.env does the same without PowerShell (user.example.env).

# --- Frame generation ---
# Which frame generator (dlss, fsr, mvfg, ditto) and how many pictures (off, 2x, 3x, 4x, 5x, 6x):
# $env:CINDER_FRAME_GENERATOR = 'fsr'
# $env:CINDER_FRAME_GENERATION = '2x'
# MFG Unlocker (DLSS frame generation on RTX 30-series): its DLL goes in the mfg folder, or name the file:
# $env:CINDER_MFG_UNLOCKER = '1'
# $env:CINDER_MFG_UNLOCKER_DLL = 'D:\Tools\mfg-unlocker\the-file.dll'
# Frame generation 2x-6x with OptiScaler + MFG Unlocker (see FRAME-GENERATION.md):
# $env:CINDER_MFG_UNLOCKER = '1'
# $env:CINDER_FG_BACKEND = 'streamline'
# Your own folder of DLSS / FSR runtime DLLs (as for OptiScaler or a newer Streamline) in place of bin\dlss
# and bin\fsr:
# $env:CINDER_DLSS_PATH = 'D:\Tools\my-dlss'
# $env:CINDER_FSR_PATH = Join-Path $here 'my-fsr'
# Variables for other tools are set the same way:
# $env:DXVK_HUD = 'fps'

# --- Stream budget ---
# In MB. The same as stream_budget in options.ini; set here, it wins over options.ini.
# $opt['stream_budget'] = '3000'

# --- Cinder switches ---
# Any CINDER_ switch from the release notes or an issue. The launcher clears every CINDER_ variable of the shell
# it is started in, so here (or in user.env) is the place to set them.
# $env:CINDER_HDR = '1'
# $env:CINDER_PACK_COPIES = '0'
