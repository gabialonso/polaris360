@echo off
:wait
powershell -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='Stop'; Invoke-WebRequest http://10.0.2.2:8000/start.ps1 -UseBasicParsing -OutFile $env:TEMP\start.ps1" && goto run
ping -n 4 127.0.0.1 >nul
goto wait
:run
powershell -NoProfile -ExecutionPolicy Bypass -File %TEMP%\start.ps1
