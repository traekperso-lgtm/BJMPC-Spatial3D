@echo off
rem ============================================================================
rem  Spatial3D - installation automatique (double-clic)
rem  1. Installe CMake et les outils de compilation C++ Microsoft si absents (winget)
rem  2. Compile et teste Spatial3D
rem  3. Installe dans %LOCALAPPDATA%\Spatial3D + raccourcis (Bureau, menu Demarrer)
rem     Spatial3D.exe = interface graphique ; spatial3d-cli.exe = ligne de commande
rem ============================================================================
setlocal EnableExtensions EnableDelayedExpansion
title Spatial3D - installation
cd /d "%~dp0"
set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
set "VSSETUP=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\setup.exe"
set "INSTALL=%LOCALAPPDATA%\Spatial3D"

echo.
echo  ==============================================
echo   Spatial3D - installation automatique
echo  ==============================================
echo.

rem ---------- 0. winget ----------
where winget >nul 2>&1
if errorlevel 1 (
  echo  winget est introuvable.
  echo  Installez "Programme d'installation d'application" depuis le Microsoft Store,
  echo  puis relancez ce fichier.
  goto :err
)

rem ---------- 1. CMake ----------
call :findcmake
if not defined CMAKE (
  echo [1/4] Installation de CMake...
  winget install -e --id Kitware.CMake --source winget --silent --accept-package-agreements --accept-source-agreements
  call :findcmake
)
if not defined CMAKE (
  echo  CMake n'a pas pu etre installe.
  goto :err
)
echo [1/4] CMake : OK

rem ---------- 2. Outils de compilation C++ ----------
call :findvs
if not defined VSPATH (
  echo [2/4] Installation des outils de compilation C++ Microsoft
  echo       environ 3 Go, de 5 a 20 minutes - acceptez la demande d'autorisation Windows
  winget install -e --id Microsoft.VisualStudio.2022.BuildTools --source winget --accept-package-agreements --accept-source-agreements --override "--quiet --wait --norestart --nocache --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
  call :findvs
)
if not defined VSPATH call :addvctools
if not defined VSPATH (
  echo  Les outils C++ ne sont pas disponibles. Si Windows demande un redemarrage,
  echo  redemarrez puis relancez ce fichier.
  goto :err
)
echo [2/4] Outils C++ : OK  (!VSPATH!)

rem ---------- 3. Compilation + tests ----------
echo [3/4] Compilation...
"%CMAKE%" -S . -B build -A x64 %*
if errorlevel 1 goto :err
"%CMAKE%" --build build --config Release
if errorlevel 1 goto :err
"%CTEST%" --test-dir build -C Release --output-on-failure
if errorlevel 1 goto :err
echo [3/4] Compilation et tests : OK

rem ---------- 4. Installation + raccourcis ----------
echo [4/4] Installation dans %INSTALL%
if not exist "%INSTALL%" mkdir "%INSTALL%"
rem Une version precedente tourne ? On la ferme (la sortie audio est remise juste apres)
set "WASRUNNING="
tasklist /fi "imagename eq Spatial3D.exe" 2>nul | find /i "Spatial3D.exe" >nul && set "WASRUNNING=1"
if defined WASRUNNING taskkill /f /im Spatial3D.exe >nul 2>&1
if defined WASRUNNING timeout /t 1 /nobreak >nul
if not exist build\Release\Spatial3D.exe (echo  Introuvable : build\Release\Spatial3D.exe & goto :err)
if not exist build\Release\spatial3d-cli.exe (echo  Introuvable : build\Release\spatial3d-cli.exe & goto :err)
copy /y build\Release\Spatial3D.exe "%INSTALL%\" >nul || (echo  Copie impossible de Spatial3D.exe : fichier utilise ? & goto :err)
copy /y build\Release\spatial3d-cli.exe "%INSTALL%\" >nul || (echo  Copie impossible de spatial3d-cli.exe : fichier utilise ? & goto :err)
copy /y build\Release\*.dll "%INSTALL%\" >nul 2>&1
rem anciennes DLL FFmpeg (versions avec lecteur de fichiers)
del /q "%INSTALL%\avcodec-*.dll" "%INSTALL%\avformat-*.dll" "%INSTALL%\avutil-*.dll" "%INSTALL%\avfilter-*.dll" "%INSTALL%\avdevice-*.dll" "%INSTALL%\swresample-*.dll" "%INSTALL%\swscale-*.dll" >nul 2>&1
if exist "%INSTALL%\Spatial3D-lancer.bat" del /q "%INSTALL%\Spatial3D-lancer.bat"
copy /y Spatial3D-temps-reel.bat "%INSTALL%\" >nul
copy /y README.md "%INSTALL%\" >nul
for %%F in (*.sofa) do copy /y "%%F" "%INSTALL%\" >nul
if defined WASRUNNING "%INSTALL%\spatial3d-cli.exe" --restaurer >nul 2>&1
powershell -NoProfile -ExecutionPolicy Bypass -File tools\raccourcis.ps1 -Install "%INSTALL%"

echo.
echo  ==============================================
echo   Installation terminee
echo  ==============================================
echo   Lancez "Spatial3D" depuis le Bureau ou le menu Demarrer.
choice /c ON /m " Lancer Spatial3D maintenant"
if not errorlevel 2 start "" "%INSTALL%\Spatial3D.exe"
echo.
pause
exit /b 0

rem ============================================================================
:findcmake
set "CMAKE="
set "CTEST="
for /f "delims=" %%C in ('where cmake 2^>nul') do if not defined CMAKE set "CMAKE=%%C"
if not defined CMAKE if exist "%ProgramFiles%\CMake\bin\cmake.exe" set "CMAKE=%ProgramFiles%\CMake\bin\cmake.exe"
if defined CMAKE for %%I in ("!CMAKE!") do set "CTEST=%%~dpIctest.exe"
exit /b 0

:findvs
set "VSPATH="
if exist "%VSWHERE%" for /f "usebackq delims=" %%P in (`call "%VSWHERE%" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VSPATH=%%P"
exit /b 0

rem Visual Studio present mais sans le C++ : on ajoute la charge de travail (droits admin)
:addvctools
if not exist "%VSWHERE%" exit /b 0
set "ANYVS="
for /f "usebackq delims=" %%P in (`call "%VSWHERE%" -latest -products * -property installationPath`) do set "ANYVS=%%P"
if not defined ANYVS exit /b 0
echo       Ajout du C++ a l'installation Visual Studio existante...
powershell -NoProfile -Command "Start-Process -Verb RunAs -Wait -FilePath '%VSSETUP%' -ArgumentList 'modify','--installPath','\"%ANYVS%\"','--add','Microsoft.VisualStudio.Workload.VCTools','--includeRecommended','--quiet','--norestart'"
call :findvs
exit /b 0


:err
echo.
echo  *** ECHEC de l'installation - voir les messages ci-dessus ***
echo.
pause
exit /b 1
