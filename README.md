# System Dashboard
 
A Task Manager-style Performance view for Windows, written in Rust with [egui](https://github.com/emilk/egui). It also has an always-on-top HUD you can leave in a corner of the screen.
 
<!-- Add a screenshot of the main window and one of the HUD here. -->
 
## Download
 
Get `system-dashboard.exe` from the latest release or the offical website and run it. There's no installer and nothing else to install. It's a single file, so keep it wherever you like.
 
Windows may show "Windows protected your PC" the first time, because the exe isn't code-signed. Click **More info**, then **Run anyway**.
 
To remove it, delete the exe and the `%APPDATA%\system-dashboard` folder.
 
## What it shows
 
| Page | Details |
| --- | --- |
| CPU | Overall graph or one graph per logical processor. Utilization, speed, processes, up time, cores, logical processors. |
| Memory | Usage graph and composition bar. In use, available, total, page file. |
| Disk | One entry per physical disk. Active time, read/write speed, average response time, capacity, drive type. |
| Network | One entry per adapter. Send/receive in bits per second, link speed. |
| GPU | Utilization (busiest engine), dedicated and shared memory. Works with NVIDIA, AMD and Intel. |
 
Graphs cover the last 60 seconds. Hover over one to read the value at that point. The "Smooth graphs" checkbox in the footer switches between continuous scrolling and one step per update (lower CPU use).
 
## HUD overlay
 
A small window that stays above everything else, doesn't show up on the taskbar, and updates live.
 
- Choose which metrics it shows: CPU, memory, GPU, disk, network
- Vertical list or horizontal strip, with or without mini graphs
- Opacity, size, lock position, click-through
- Drag it anywhere; right-click it for Open dashboard, Hide HUD, lock, click-through and Quit
- Values turn amber above 70% and red above 90%
 
Configure it from **HUD overlay** at the bottom of the sidebar. There's a live preview on that page.
 
### Running in the background
 
If the HUD is on and you close the main window, the app hides to the system tray and the HUD keeps running. Click the tray icon to bring the dashboard back, or right-click it for Open dashboard / Hide HUD / Quit. You can turn this off under HUD overlay > Behavior, in which case closing the window quits.
 
## Requirements
 
- Windows 10 or 11, 64-bit. The HUD's rounded corners and the dark title bar need Windows 11; on Windows 10 everything else works but the corners are square.
- An English-language Windows install for the disk, network and GPU pages (see Limitations).
 
## Building from source
 
Only needed if you want to change the code. You'll need a recent stable Rust toolchain and the Visual Studio C++ Build Tools.
 
1. Install Rust from [rustup.rs](https://rustup.rs). If the installer says the MSVC prerequisites are missing, install the build tools:
 
```
winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```
 
2. Clone and run:
 
```
git clone https://github.com/Matt57821/system-dashboard.git
cd system-dashboard
cargo run --release
```
 
The first build downloads and compiles the dependencies and takes a few minutes. The finished program is `target\release\system-dashboard.exe`.
 
## Settings
 
Saved automatically to `%APPDATA%\system-dashboard\settings.cfg` (plain `key=value` text). Delete the file to go back to the defaults.
 
## How it works
 
- CPU, memory, process count and up time come from the [sysinfo](https://crates.io/crates/sysinfo) crate, sampled once a second.
- Disk, network and GPU figures are read from Windows performance counters by running the built-in `typeperf` tool. Each of the three runs in its own thread, so a missing counter set doesn't affect the others. These update roughly every 1.5 seconds.
- GPU names come from a one-off `Get-CimInstance Win32_VideoController` call.
- Window opacity, rounded corners, the taskbar hiding and the tray icon use the Win32 API through [windows-sys](https://crates.io/crates/windows-sys).
- The HUD is a second egui viewport fed from the same shared data as the main window, which is why it keeps updating while the main window is hidden.
 
## Limitations
 
- **English Windows only for disk, network and GPU.** `typeperf` takes counter names in the system language, and the names here are English. On other languages those pages stay empty and the footer says so. CPU and memory work everywhere.
- Threads and handles aren't shown (sysinfo doesn't expose them). The CPU page shows the process count only.
- GPU utilization is the busiest engine type per adapter, which is close to but not identical to what Task Manager reports. With more than one GPU they're labelled GPU 0, GPU 1 and so on; the adapter names are listed but not matched to each entry.
- Network adapters are filtered by name to hide virtual and filter-driver entries. Some adapters may be hidden or shown unexpectedly.
- The page file figure comes from sysinfo and may not match Task Manager's "Committed".
- HUD opacity applies to the whole window, text included.
- With click-through on, the HUD ignores the mouse completely. Turn it off from the HUD overlay page.
 
## Project layout
 
```
src/
  main.rs      window, sidebar, pages
  hud.rs       HUD config, drawing and settings preview
  graphs.rs    60-second series and graph drawing
  data.rs      shared live data, number formatting
  sampler.rs   background sampling (sysinfo, typeperf)
  win.rs       Win32 bits: HUD styling, title bar, tray icon
  theme.rs     colours, fonts, egui style
```
 
## License
 
Not chosen yet.
