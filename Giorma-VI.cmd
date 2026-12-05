@echo off
setlocal EnableExtensions
rem Giorma-VI launcher (formerly VIctory-Didgori / VIctory-Lite): settings measured on a 16 GB RAM / 6 GB VRAM laptop (RTX 2060 Mobile).
rem See README.md, "Giorma-VI". Usage, any of:
rem   - put this folder's files into your own dump's folder (beside game_scarlett_master.exe) and run it
rem   - Giorma-VI.cmd "D:\your\dump\game_scarlett_master.exe"
rem   - set VICTORY_GAME_DIR to the folder of your own dump and run Giorma-VI.cmd
rem First time: Setup-Giorma-VI.cmd (shaders), play once to the first scene, then Build-Pipelines.cmd.

set "root=%~dp0"
rem Prefer a freshly built cargo release binary in a source checkout; fall back to root victory.exe (release zip) or diag.
set "exe=%root%target\release\victory.exe"
if not exist "%exe%" set "exe=%root%victory.exe"
if not exist "%exe%" set "exe=%root%target\diag\victory.exe"
if not exist "%exe%" (
  echo victory.exe not found. Use the release zip, or build: cargo build --locked --release -p victory
  pause & exit /b 1
)

set "game=%~1"
if not defined game if defined VICTORY_GAME_DIR set "game=%VICTORY_GAME_DIR%\game_scarlett_master.exe"
if not defined game if exist "%root%game_scarlett_master.exe" set "game=%root%game_scarlett_master.exe"
if not defined game if exist "%root%..\game_scarlett_master.exe" set "game=%root%..\game_scarlett_master.exe"
if not defined game (
  echo Put these files beside your own dump's game_scarlett_master.exe, pass its path, or set VICTORY_GAME_DIR.
  pause & exit /b 2
)
if not exist "%game%" (
  echo Not found: %game%
  pause
  exit /b 2
)
for %%I in ("%game%") do set "game_dir=%%~dpI"
for %%I in ("%game_dir%.") do set "game_dir=%%~fI"

rem ---- Clear inherited VICTORY_* switches from any previous run (SAVE AND RESTART) ----
rem Preserve only path overrides and one-shot preload flag so turning off or resetting a setting in F1 always takes effect.
set "_keep_preload=%VICTORY_PRELOAD%"
set "_keep_home=%VICTORY_HOME%"
set "_keep_adapter=%VICTORY_ADAPTER%"
set "_keep_config=%VICTORY_CONFIG%"
set "_keep_game_dir=%VICTORY_GAME_DIR%"
set "_keep_cache_dir=%VICTORY_CACHE_DIR%"
set "_keep_data_dir=%VICTORY_DATA_DIR%"
set "_keep_streamline_dir=%VICTORY_STREAMLINE_DIR%"
set "_keep_fidelityfx_dir=%VICTORY_FIDELITYFX_DIR%"
set "_keep_log=%VICTORY_LOG%"
for /f "delims==" %%v in ('set VICTORY_ 2^>nul') do set "%%v="
if defined _keep_home set "VICTORY_HOME=%_keep_home%"
if defined _keep_adapter set "VICTORY_ADAPTER=%_keep_adapter%"
if defined _keep_config set "VICTORY_CONFIG=%_keep_config%"
if defined _keep_game_dir set "VICTORY_GAME_DIR=%_keep_game_dir%"
if defined _keep_cache_dir set "VICTORY_CACHE_DIR=%_keep_cache_dir%"
if defined _keep_data_dir set "VICTORY_DATA_DIR=%_keep_data_dir%"
if defined _keep_streamline_dir if exist "%_keep_streamline_dir%\sl.interposer.dll" set "VICTORY_STREAMLINE_DIR=%_keep_streamline_dir%"
if defined _keep_fidelityfx_dir if exist "%_keep_fidelityfx_dir%\amd_fidelityfx_loader_dx12.dll" set "VICTORY_FIDELITYFX_DIR=%_keep_fidelityfx_dir%"
if defined _keep_log set "VICTORY_LOG=%_keep_log%"

rem ---- Default Lite / Didgori settings (seeded BEFORE victory-settings.txt) ----
rem Submission and copy machinery
set "VICTORY_THIN=1"
set "VICTORY_JOIN_PARTS=16"
set "VICTORY_JOIN_LISTS=96"
set "VICTORY_LATE_WAIT_LISTS=512"
set "VICTORY_RELAY=2"
set "VICTORY_RELAY_COPY=1"
set "VICTORY_WIDE_BACK=1"
set "VICTORY_CARD_REHASH_RUNS=1"
set "VICTORY_JOIN_COPIES=1"
set "VICTORY_CARD_STEPS=2"
set "VICTORY_PLACED_READS=1"
set "VICTORY_FILL_TITLE=1"
set "VICTORY_CARD_AWAKE=0"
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
set "VICTORY_TEXTURE_STAGE_MS=80"
rem Textures the card has no room for go to the PC's memory while the shared memory is under this share
rem of its budget: at 75 the walls of Jason's house stayed black at 1080p (75 again with frame generation).
set "VICTORY_TEXTURES_IN_PC_PERCENT=85"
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
set "VICTORY_AMBIENT_SPECULAR="
set "VICTORY_EARLY_DEPTH=1"
set "VICTORY_LEAVE_OUT=02384a60fda6f2d0,731a39171b568298"
set "VICTORY_PIPELINE_BOOK=1"
set "VICTORY_SLOT_EVICT=1"
set "VICTORY_ALLOCATOR_TRIM=1"
set "VICTORY_BUDGET_PACK=1"

rem Low-memory / 6 GB VRAM tuning (16 GB RAM, 6 GB VRAM)
set "VICTORY_PIPELINE_LOWEST=0"
set "VICTORY_WINDOW_KB=64"
set "VICTORY_WINDOW_TAILS=1"
set "VICTORY_WINDOW_REACH_KB=512"
set "VICTORY_WINDOW_EVICT=1"
set "VICTORY_TEXTURE_POOL=0"
set "VICTORY_TEXTURE_ROOM_PERCENT=90"
set "VICTORY_CARD_ROOM_FOR_TARGETS_MB=1024"
set "VICTORY_AMBIENT=1.5"
set "VICTORY_WINDOW_SCALE=1.5"
set "VICTORY_D3D12_DRED=faults"

rem Visual fixes (painted lockers and bare indoor metals)
set "VICTORY_SPAN_FIX=1"
set "VICTORY_SPECULAR_FLOOR=1"

rem First-run F1 menu defaults (Frame Gen and MFG Unlocker OFF by default for 6 GB VRAM stability;
rem Input Mode AUTO so Xbox controllers, DualSense, and keyboard work cleanly out of the box).
set "VICTORY_MENU_CONSOLE=series-s"
set "VICTORY_MENU_RES=1440"
set "VICTORY_MENU_S_RES=720"
set "VICTORY_MENU_DLSS=quality"
set "VICTORY_MENU_FRAMEGEN=0"
set "VICTORY_MENU_FG_TYPE=auto"
set "VICTORY_MFG_UNLOCKER="
set "VICTORY_REFLEX="
set "VICTORY_MENU_FPS=1000"
set "VICTORY_FPS_LINE=1"
set "VICTORY_PANEL=0"
set "VICTORY_FULLSCREEN="
set "VICTORY_INPUT_MODE="
set "VICTORY_MOUSE_CAPTURE="
set "VICTORY_MNK="
set "VICTORY_IME_ENGLISH="
set "VICTORY_MOUSE_SENS=3.0"
set "VICTORY_WATER_LIGHT="
set "VICTORY_ASYNC_SUBMIT="

rem ---- Apply user-saved F1 choices (victory-settings.txt ALWAYS wins over Lite defaults) ----
set "_user_tex_room="
set "_user_pc_pct="
set "VICTORY_MENU_FILE=%root%victory-settings.txt"
if exist "%VICTORY_MENU_FILE%" (
  for /f "usebackq eol=# tokens=1,* delims==" %%a in ("%VICTORY_MENU_FILE%") do call :apply_setting "%%a" "%%b"
)

rem Validate menu choices without clobbering valid saved settings
if not defined VICTORY_MENU_CONSOLE set "VICTORY_MENU_CONSOLE=series-s"
if /i not "%VICTORY_MENU_CONSOLE%"=="series-s" if /i not "%VICTORY_MENU_CONSOLE%"=="series-x" set "VICTORY_MENU_CONSOLE=series-s"
if not defined VICTORY_MENU_RES set "VICTORY_MENU_RES=1440"
if not defined VICTORY_MENU_S_RES set "VICTORY_MENU_S_RES=720"
if "%VICTORY_MENU_S_RES%"=="626" set "VICTORY_MENU_S_RES=720"
if "%VICTORY_MENU_S_RES%"=="540" set "VICTORY_MENU_S_RES=720"
if not defined VICTORY_MENU_DLSS set "VICTORY_MENU_DLSS=quality"
if not defined VICTORY_MENU_FG_TYPE set "VICTORY_MENU_FG_TYPE=auto"
if /i not "%VICTORY_MENU_FG_TYPE%"=="auto" if /i not "%VICTORY_MENU_FG_TYPE%"=="dlss" if /i not "%VICTORY_MENU_FG_TYPE%"=="fsr" set "VICTORY_MENU_FG_TYPE=auto"
if not defined VICTORY_MENU_FRAMEGEN set "VICTORY_MENU_FRAMEGEN=0"
if "%VICTORY_MENU_FRAMEGEN%"=="1" set "VICTORY_MENU_FRAMEGEN=2"
set "_fg_ok="
for %%n in (0 2 3 4 5 6) do if "%VICTORY_MENU_FRAMEGEN%"=="%%n" set "_fg_ok=1"
if not defined _fg_ok set "VICTORY_MENU_FRAMEGEN=0"

rem ---- Derive runtime switches from loaded F1 choices ----
rem 1. Controls (Xbox/XInput, DualSense, Keyboard, Mouse & Keyboard)
set "_ctrl_only="
if /i "%VICTORY_INPUT_MODE%"=="gamepad" set "_ctrl_only=1"
if /i "%VICTORY_INPUT_MODE%"=="dualsense" set "_ctrl_only=1"
set "VICTORY_MNK_BINDINGS="
set "VICTORY_MOUSE_LOOK="
set "VICTORY_MOUSE_WARP="
if "%VICTORY_MNK%"=="1" if not defined _ctrl_only (
  if exist "%root%bindings.ini" (
    set "VICTORY_MNK_BINDINGS=%root%bindings.ini"
  ) else if exist "%LOCALAPPDATA%\victory\bindings.ini" (
    set "VICTORY_MNK_BINDINGS=%LOCALAPPDATA%\victory\bindings.ini"
  )
)

rem 2. NVIDIA DLSS (auto-downloaded by victory.exe if enabled and missing)
if not defined VICTORY_STREAMLINE_DIR (
  if exist "%root%nvidia-sdk\Streamline\bin\x64\sl.interposer.dll" set "VICTORY_STREAMLINE_DIR=%root%nvidia-sdk\Streamline\bin\x64"
)
if not defined VICTORY_STREAMLINE_DIR if defined VICTORY_HOME (
  if exist "%VICTORY_HOME%\nvidia-sdk\Streamline\bin\x64\sl.interposer.dll" set "VICTORY_STREAMLINE_DIR=%VICTORY_HOME%\nvidia-sdk\Streamline\bin\x64"
)
if not defined VICTORY_STREAMLINE_DIR (
  if exist "%LOCALAPPDATA%\victory\nvidia-sdk\Streamline\bin\x64\sl.interposer.dll" set "VICTORY_STREAMLINE_DIR=%LOCALAPPDATA%\victory\nvidia-sdk\Streamline\bin\x64"
)
set "VICTORY_DLSS=0"
set "VICTORY_DLSS_MODE="
if /i not "%VICTORY_MENU_DLSS%"=="off" (
  set "VICTORY_DLSS=1"
  set "VICTORY_DLSS_MODE=%VICTORY_MENU_DLSS%"
)

rem 3. Console and picture / output size
set "VICTORY_OUTPUT="
set "VICTORY_NATIVE_1440P="
set "VICTORY_RENDER_1080P="
if /i "%VICTORY_MENU_CONSOLE%"=="series-s" (
  if "%VICTORY_DLSS%"=="1" (
    if "%VICTORY_MENU_S_RES%"=="720" set "VICTORY_OUTPUT=1280x720"
    if "%VICTORY_MENU_S_RES%"=="936" set "VICTORY_OUTPUT=1664x936"
  ) else (
    set "VICTORY_MENU_S_RES=1080"
  )
) else (
  if /i "%VICTORY_MENU_RES%"=="1440" set "VICTORY_NATIVE_1440P=1"
  if /i "%VICTORY_MENU_RES%"=="1080to1440" set "VICTORY_RENDER_1080P=1"
)

rem 4. Frame Generation (Native DLSS FG, AMD FSR 3 FG, and MFG Unlocker)
set "VICTORY_FRAMEGEN="
set "VICTORY_FSR_FRAMEGEN="
set "VICTORY_FRAMEGEN_X="
if not defined VICTORY_FIDELITYFX_DIR if defined VICTORY_HOME (
  if exist "%VICTORY_HOME%\amd-fidelityfx\amd_fidelityfx_loader_dx12.dll" set "VICTORY_FIDELITYFX_DIR=%VICTORY_HOME%\amd-fidelityfx"
)
if not defined VICTORY_FIDELITYFX_DIR (
  if exist "%LOCALAPPDATA%\victory\amd-fidelityfx\amd_fidelityfx_loader_dx12.dll" set "VICTORY_FIDELITYFX_DIR=%LOCALAPPDATA%\victory\amd-fidelityfx"
)
if not defined VICTORY_FIDELITYFX_DIR (
  if exist "%root%amd-sdk\FidelityFX\bin\amd_fidelityfx_loader_dx12.dll" set "VICTORY_FIDELITYFX_DIR=%root%amd-sdk\FidelityFX\bin"
)
if not defined VICTORY_FIDELITYFX_DIR (
  if exist "%root%fidelityfx\amd_fidelityfx_loader_dx12.dll" set "VICTORY_FIDELITYFX_DIR=%root%fidelityfx"
)
if not "%VICTORY_MENU_FRAMEGEN%"=="0" (
  if "%VICTORY_DLSS%"=="1" (
    set "VICTORY_FRAMEGEN_X=%VICTORY_MENU_FRAMEGEN%"
    if /i "%VICTORY_MENU_FG_TYPE%"=="dlss" (
      set "VICTORY_FRAMEGEN=1"
    ) else if /i "%VICTORY_MENU_FG_TYPE%"=="fsr" (
      set "VICTORY_FSR_FRAMEGEN=1"
    ) else (
      set "VICTORY_FRAMEGEN=1"
      set "VICTORY_FSR_FRAMEGEN=1"
    )
    if not "%VICTORY_THIN%"=="1" set "VICTORY_ASYNC_SUBMIT=1"
    if not defined _user_tex_room set "VICTORY_TEXTURE_ROOM_PERCENT=78"
    if not defined _user_pc_pct set "VICTORY_TEXTURES_IN_PC_PERCENT=75"
  ) else (
    echo Note: Frame Generation needs DLSS upscaling ON in F1 ^(currently OFF^).
  )
)

rem 5. Frame-rate cap (1000 = uncapped -> 1000 us; 120/60/30 -> exact microsecond interval)
set /a "_fps_num=%VICTORY_MENU_FPS%" 2>nul
if not defined _fps_num set "_fps_num=1000"
if %_fps_num% LEQ 0 set "_fps_num=1000"
if %_fps_num% GTR 1000 set "_fps_num=1000"
set "VICTORY_MENU_FPS=%_fps_num%"
set /a "VICTORY_FRAME_INTERVAL_US=1000000/%_fps_num%"

rem 6. Restart wiring for F1 "SAVE AND RESTART NOW" and "PRELOAD SHADERS"
set "_ps_game=%game:'=''%"
set "VICTORY_MENU_PLAY=%~f0"
set "VICTORY_MENU_ARGS='%_ps_game%'"

rem Preload shaders if requested from F1 ("PRELOAD SHADERS")
if "%_keep_preload%"=="1" (
  echo Preloading shaders before launch ^(F1: PRELOAD SHADERS^)...
  pushd "%root%"
  "%exe%" preload "%game_dir%"
  popd
)

if not defined VICTORY_LOG set "VICTORY_LOG=info"

rem One log per start in logs\ next to this file (console stays live for downloads / FG / MFG status)
set "stamp="
for /f "usebackq delims=" %%t in (`powershell -NoProfile -Command "Get-Date -Format yyyyMMdd-HHmmss"`) do set "stamp=%%t"
if not defined stamp set "stamp=%RANDOM%%RANDOM%"
if not exist "%root%logs" mkdir "%root%logs"
set "log=%root%logs\lite-%stamp%.log"
set "VICTORY_LOG_FILE=%log%"

set "_show_pic=%VICTORY_MENU_S_RES%p"
if /i "%VICTORY_MENU_CONSOLE%"=="series-x" set "_show_pic=%VICTORY_MENU_RES%"
set "_show_input=%VICTORY_INPUT_MODE%"
if not defined _show_input set "_show_input=auto"
set "_show_mnk=off"
if "%VICTORY_MNK%"=="1" if not defined _ctrl_only set "_show_mnk=on"
set "_show_mfg=off"
if "%VICTORY_MFG_UNLOCKER%"=="1" set "_show_mfg=on"

echo Giorma-VI (%exe%)
echo Profile: %VICTORY_MENU_CONSOLE% (%_show_pic%), DLSS %VICTORY_MENU_DLSS%, FG %VICTORY_MENU_FRAMEGEN%x (%VICTORY_MENU_FG_TYPE%), MFG %_show_mfg%, FPS cap %VICTORY_MENU_FPS%
echo Input: %_show_input%, MnK %_show_mnk%  ^|  Log: %log%
echo (Press F1 in-game to change any setting.)

pushd "%root%"
"%exe%" run "%game%" --console %VICTORY_MENU_CONSOLE% --execute
set "rc=%errorlevel%"
popd
if not "%rc%"=="0" (
  echo.
  echo Exit code: %rc%  ^(log: %log%^)
  pause
)
exit /b %rc%

:apply_setting
set "_k=%~1"
if not defined _k goto :eof
if /i not "%_k:~0,8%"=="VICTORY_" goto :eof
set "%_k%=%~2"
if /i "%_k%"=="VICTORY_TEXTURE_ROOM_PERCENT" set "_user_tex_room=1"
if /i "%_k%"=="VICTORY_TEXTURES_IN_PC_PERCENT" set "_user_pc_pct=1"
goto :eof
