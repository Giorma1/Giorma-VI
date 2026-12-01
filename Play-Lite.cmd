@echo off
setlocal EnableExtensions
rem VIctory-Didgori launcher (formerly VIctory-Lite): settings measured on a 16 GB RAM / 6 GB VRAM laptop (RTX 2060 Mobile).
rem See README.md, "VIctory-Didgori". Usage, any of:
rem   - put this folder's files into your own dump's folder (beside game_scarlett_master.exe) and run it
rem   - Play-Lite.cmd "D:\your\dump\game_scarlett_master.exe"
rem   - set VICTORY_GAME_DIR to the folder of your own dump and run Play-Lite.cmd
rem First time: Setup-Lite.cmd (shaders), play once to the first scene, then Build-Pipelines.cmd.

set "root=%~dp0"
set "exe=%root%victory.exe"
if not exist "%exe%" set "exe=%root%target\release\victory.exe"
if not exist "%exe%" set "exe=%root%target\diag\victory.exe"
if not exist "%exe%" (
  echo victory.exe not found. Use the release zip, or build: cargo build --locked --release -p victory
  pause & exit /b 1
)
set "game=%~1"
if not defined game if defined VICTORY_GAME_DIR set "game=%VICTORY_GAME_DIR%\game_scarlett_master.exe"
if not defined game if exist "%root%game_scarlett_master.exe" set "game=%root%game_scarlett_master.exe"
if not defined game (
  echo Put these files beside your own dump's game_scarlett_master.exe, pass its path, or set VICTORY_GAME_DIR.
  pause & exit /b 2
)
if not exist "%game%" ( echo Not found: %game% & pause & exit /b 2 )

rem ---- The fork's own settings (scripts\play-foxhound.ps1) ----
set "VICTORY_THIN=1"
rem Wider submission joining and in-flight list headroom (17 -> 15 submissions/frame)
set "VICTORY_JOIN_PARTS=16"
set "VICTORY_JOIN_LISTS=96"
set "VICTORY_LATE_WAIT_LISTS=512"
set "VICTORY_RELAY=2"
set "VICTORY_RELAY_COPY=1"
set "VICTORY_WIDE_BACK=1"
set "VICTORY_CARD_REHASH_RUNS=1"
set "VICTORY_JOIN_COPIES=1"
set "VICTORY_CARD_STEPS=2"
rem Placed-copy reads on the card + title-side upload fills: eliminates ~36-45 ms GPU drain waits
set "VICTORY_PLACED_READS=1"
set "VICTORY_FILL_TITLE=1"
rem Dummy GPU spin-loop off: saves GPU load and heat on a 6 GB laptop card
set "VICTORY_CARD_AWAKE=0"
rem Handle write faults without holding the global guards lock (70 -> 5 ms lock wait/frame)
set "VICTORY_FAULT_UNLOCKED=1"
set "VICTORY_CARD_BUFFERS_MIN_KB=64"
set "VICTORY_INDIRECT_WINDOW=1"
set "VICTORY_INDIRECT_BATCH=2"
set "VICTORY_UPLOAD_AHEAD=1"
set "VICTORY_SHOW_AFTER=1"
set "VICTORY_MAP_THREADS=1"
set "VICTORY_WC_NO_BACK=1"
set "VICTORY_WC_NO_BACK_MIN_KB=1024"
set "VICTORY_SOFT_VIEWS=copies"
set "VICTORY_RIPE_BLOCKS=0"
set "VICTORY_TEXTURE_NO_WAIT=1"
set "VICTORY_TEXTURE_CATCHUP=0"
rem Texture uploads: 80 ms a pass (16 in the base settings; 250 the emulator's default). At 16 the
rem open world uploaded 3,000-4,500 textures a minute and walls stayed black for 10+ minutes; at 80,
rem 4,000 left waiting after 4 minutes instead of 24,000, fps 5.2 -> 6.7, shared memory 6.0 of 7.4 GB.
set "VICTORY_TEXTURE_STAGE_MS=80"
rem Textures the card has no room for go to the PC's memory while shared memory is under 75%
set "VICTORY_TEXTURES_IN_PC_PERCENT=75"
set "VICTORY_LEVELS_ON_DEMAND=0"
set "VICTORY_PRELUDE_UPLOADS=1"
set "VICTORY_SHOW_NEW_LATER=1"
set "VICTORY_POOL_SMALL=0"
set "VICTORY_TABLED_REREAD=1"
set "VICTORY_QUEUE_HOST_TEXTURES=0"
set "VICTORY_HEAP_SYNC_FIRST=1"
set "VICTORY_SYNC_IN_PLACE=1"
set "VICTORY_SPANS_QUICK=1"
set "VICTORY_SYNC_FINE=1"
set "VICTORY_HEAP_SYNC_AT_SUBMIT=1"
set "VICTORY_AMBIENT_AIR=1.5"
rem The stand-in's reflection estimate off, as upstream has it since 2026-11-28: it took garbage colours
rem (vehicles green or purple, white and coloured dots on car paint). F1: REFLECTION ESTIMATE turns it on.
set "VICTORY_AMBIENT_SPECULAR="
set "VICTORY_EARLY_DEPTH=1"
set "VICTORY_LEAVE_OUT=02384a60fda6f2d0,731a39171b568298"
set "VICTORY_PIPELINE_BOOK=1"
rem Upstream's memory stack (on by default there since 2026-11-28): unused texture slots given back,
rem old command allocators renewed, small buffers packed
set "VICTORY_SLOT_EVICT=1"
set "VICTORY_ALLOCATOR_TRIM=1"
set "VICTORY_BUDGET_PACK=1"

rem ---- VIctory-Didgori: low memory (16 GB RAM, 6 GB VRAM) ----
rem Pipeline compilers not starved on 6-core CPUs
set "VICTORY_PIPELINE_LOWEST=0"
rem Smaller copies of title memory: 64 KB windows (the open world ran the shared memory out at 512),
rem tails for windows without a length
set "VICTORY_WINDOW_KB=64"
set "VICTORY_WINDOW_TAILS=1"
rem A view without a length reads 512 KB past its 4 MB window (upstream's reach, 2 MB there):
rem meshes whose streams began near a window's end read zeros and drew stretched triangles.
rem 2 MB ran the shared GPU memory out on 16 GB; 512 KB costs about 0.5 GB.
set "VICTORY_WINDOW_REACH_KB=512"
rem Under shared-memory pressure (85% of its budget), idle windows' slots are put back to null so the
rem windows can go (local change; the open world grew them to 5 GB and ran the shared memory out)
set "VICTORY_WINDOW_EVICT=1"
rem Texture pool off: ~1 GB less shared GPU memory, ~700 MB less VRAM
set "VICTORY_TEXTURE_POOL=0"
set "VICTORY_TEXTURE_ROOM_PERCENT=90"
rem Render-target reserve sized for 720p: at 3,072 MB it is never let go there, textures starve (black walls)
set "VICTORY_CARD_ROOM_FOR_TARGETS_MB=1024"
rem Stand-in light; for a floor in dark rooms use e.g. 1.5+0.3
set "VICTORY_AMBIENT=1.5"
rem Mouse as the right stick (camera); left button RT, right button LT
rem Window 1.5x the title's size (1920x1080 for 720p output; the picture is stretched, the render size stays)
set "VICTORY_WINDOW_SCALE=1.5"
set "VICTORY_MOUSE_CAPTURE=1"
rem Keys and mouse from bindings.ini (upstream's mouse and keyboard, ItsMK1/VIctory-MnK-patches):
rem Shift sprint, Space jump, F enter vehicle, Ctrl crouch. Without the file: our own mouse look.
if exist "%root%bindings.ini" (
    set "VICTORY_MNK_BINDINGS=%root%bindings.ini"
    set "VICTORY_MOUSE_LOOK=0"
    set "VICTORY_MOUSE_WARP=0"
) else (
    set "VICTORY_MOUSE_LOOK=1"
    set "VICTORY_MOUSE_WARP=1"
)
if not defined VICTORY_MOUSE_SENS set "VICTORY_MOUSE_SENS=3.0"

rem ---- The F1 menu ----
rem What it saves (victory-settings.txt beside this file) goes over the settings above; an empty
rem value unsets a switch. "SAVE AND RESTART" in F1 starts this launcher again. Its own choices:
rem DLSS, the picture size, the frame-rate cap and the console.
set "VICTORY_MENU_FILE=%root%victory-settings.txt"
if exist "%VICTORY_MENU_FILE%" for /f "usebackq eol=# tokens=1,* delims==" %%a in ("%VICTORY_MENU_FILE%") do set "%%a=%%b"
if not defined VICTORY_MENU_DLSS set "VICTORY_MENU_DLSS=quality"
if not defined VICTORY_MENU_S_RES set "VICTORY_MENU_S_RES=720"
if "%VICTORY_MENU_S_RES%"=="626" set "VICTORY_MENU_S_RES=720"
if "%VICTORY_MENU_S_RES%"=="540" set "VICTORY_MENU_S_RES=720"
if not defined VICTORY_MENU_CONSOLE set "VICTORY_MENU_CONSOLE=series-s"
if not defined VICTORY_MENU_FPS set "VICTORY_MENU_FPS=1000"
set "VICTORY_MENU_PLAY=%~f0"
set "VICTORY_MENU_ARGS='%game%'"

rem DLSS (quality at a 720p picture: 853x480 -> 1280x720) needs NVIDIA's Streamline DLLs
rem (Get-NVIDIA-DLSS.cmd fetches them from NVIDIA's GitHub). Without them, or with DLSS off in F1:
rem 1080p (the title's own FSR takes no smaller picture on the Series S profile).
if not defined VICTORY_STREAMLINE_DIR set "VICTORY_STREAMLINE_DIR=%root%nvidia-sdk\Streamline\bin\x64"
set "VICTORY_DLSS=0"
if /i not "%VICTORY_MENU_DLSS%"=="off" if exist "%VICTORY_STREAMLINE_DIR%\sl.interposer.dll" set "VICTORY_DLSS=1"
if "%VICTORY_DLSS%"=="0" if /i not "%VICTORY_MENU_DLSS%"=="off" echo No DLSS files in "%VICTORY_STREAMLINE_DIR%": 1080p without DLSS. Run Get-NVIDIA-DLSS.cmd once.
if "%VICTORY_DLSS%"=="1" set "VICTORY_DLSS_MODE=%VICTORY_MENU_DLSS%"
if "%VICTORY_DLSS%"=="0" set "VICTORY_MENU_DLSS=off"
rem Frame generation: DLSS's needs an RTX 40/50, and MFG Unlocker did not start it on an RTX 2060
rem with this launcher; off.
set "VICTORY_FRAMEGEN="
set "VICTORY_MENU_FRAMEGEN=0"
if "%VICTORY_DLSS%"=="0" set "VICTORY_MENU_S_RES=1080"
rem The picture size (F1: SERIES S PICTURE): the title's own modes 1280x720, 1664x936, 1920x1080 (its own);
rem any other is refused by the resolution patch. An older file's 626 or 540 runs at 720.
set "VICTORY_OUTPUT="
if /i "%VICTORY_MENU_CONSOLE%"=="series-s" (
  if "%VICTORY_MENU_S_RES%"=="720" set "VICTORY_OUTPUT=1280x720"
  if "%VICTORY_MENU_S_RES%"=="936" set "VICTORY_OUTPUT=1664x936"
)
rem The frame-rate cap (F1: FRAME RATE CAP; 1000: none, the title keeps its own 30).
set "VICTORY_FRAME_INTERVAL_US="
if not "%VICTORY_MENU_FPS%"=="1000" set /a VICTORY_FRAME_INTERVAL_US=1000000/%VICTORY_MENU_FPS%
echo Picture: %VICTORY_MENU_S_RES%p, DLSS %VICTORY_MENU_DLSS%, console %VICTORY_MENU_CONSOLE% (change them in the game with F1)

if not defined VICTORY_LOG set "VICTORY_LOG=info"
rem Page-fault data on device loss without per-command breadcrumb overhead
set "VICTORY_D3D12_DRED=faults"

rem One log per start, in logs\ next to this file
set "stamp="
for /f "usebackq delims=" %%t in (`powershell -NoProfile -Command "Get-Date -Format yyyyMMdd-HHmmss"`) do set "stamp=%%t"
if not defined stamp set "stamp=%RANDOM%%RANDOM%"
if not exist "%root%logs" mkdir "%root%logs"
set "log=%root%logs\lite-%stamp%.log"
echo Logging to "%log%" ...
pushd "%root%"
"%exe%" run "%game%" --console %VICTORY_MENU_CONSOLE% --execute > "%log%" 2>&1
set "rc=%errorlevel%"
popd
echo.
echo Exit code: %rc%  (log: %log%)
pause
exit /b %rc%
