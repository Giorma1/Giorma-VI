@echo off
setlocal EnableExtensions
rem VIctory-Didgori first-time setup, in two steps:
rem   1. Setup-Giorma-VI.cmd        translates the game's shaders (a few minutes)
rem   2. play once with Giorma-VI.cmd until the first scene, close the game, then
rem      Build-Pipelines.cmd  builds every pipeline the game uses (up to an hour; it goes on
rem                            where it stopped if you close it). Without this, most of the world
rem                            is drawn black for minutes while pipelines compile.
rem The game is found as Giorma-VI.cmd finds it: beside these files, VICTORY_GAME_DIR, or the
rem path of game_scarlett_master.exe as the second argument.

set "root=%~dp0"
set "exe=%root%victory.exe"
if not exist "%exe%" set "exe=%root%target\diag\victory.exe"
if not exist "%exe%" set "exe=%root%target\release\victory.exe"
if not exist "%exe%" ( echo victory.exe not found. & pause & exit /b 1 )

set "gamedir="
if not "%~2"=="" set "gamedir=%~dp2"
if not defined gamedir if defined VICTORY_GAME_DIR set "gamedir=%VICTORY_GAME_DIR%\"
if not defined gamedir if exist "%root%game_scarlett_master.exe" set "gamedir=%root%"
if not defined gamedir (
  echo Put these files beside your own dump's game_scarlett_master.exe, or set VICTORY_GAME_DIR.
  pause & exit /b 2
)
set "VICTORY_GAME_DIR=%gamedir:~0,-1%"

rem Half the logical processors (the physical cores on most CPUs), at least 2
set /a jobs=%NUMBER_OF_PROCESSORS% / 2
if %jobs% LSS 2 set "jobs=2"

pushd "%root%"
if /i "%~1"=="warm" (
  echo Building every pipeline the game uses with %jobs% jobs. This can take up to an hour.
  "%exe%" warm --jobs %jobs%
) else (
  if not exist "%gamedir%shaders.rpf" ( echo Not found: %gamedir%shaders.rpf & popd & pause & exit /b 2 )
  echo Translating the game's shaders with %jobs% jobs. This takes a few minutes.
  "%exe%" shaders "%gamedir%shaders.rpf" --jobs %jobs%
  echo.
  echo Done. Now play once with Giorma-VI.cmd until the first scene, close it, and run:
  echo   Build-Pipelines.cmd
)
set "rc=%errorlevel%"
popd
echo.
pause
exit /b %rc%
