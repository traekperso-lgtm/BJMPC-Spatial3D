@echo off
rem Spatial3D en direct : le son des autres applications est capture, spatialise, puis envoye a la vraie sortie.
rem La sortie par defaut de Windows n'est pas changee. Fermer cette fenetre (ou Ctrl+C) retablit le son direct.
title Spatial3D - temps reel
"%~dp0spatial3d-cli.exe" --temps-reel %*
if errorlevel 1 pause
