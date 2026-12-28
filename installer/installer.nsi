Unicode true

!define APPNAME "MultiWindowShare"
!define EXENAME "MultiWindowShare.exe"
!define UNINSTALLER "Uninstall.exe"
!define ARPKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\MultiWindowShare"
!define DATADIR "$LOCALAPPDATA\MultiWindowShare"

Name "${APPNAME}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\MultiWindowShare"
InstallDirRegKey HKCU "${ARPKEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"

!define MUI_ICON "..\crates\multiwindowshare\assets\AppIcon.ico"
!define MUI_UNICON "..\crates\multiwindowshare\assets\AppIcon.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXENAME}"
!define MUI_FINISHPAGE_RUN_TEXT "Start MultiWindowShare"
!define MUI_FINISHPAGE_TEXT_LARGE
!define MUI_FINISHPAGE_TEXT "In Discord, share the window named $\"MultiWindowShare Output$\" with sound on.$\r$\n$\r$\nMultiWindowShare sends your selected windows and their combined audio to viewers without double audio or a virtual audio cable."

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

VIProductVersion "${VIVERSION}"
VIAddVersionKey "ProductName" "${APPNAME}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "${APPNAME} Setup"
VIAddVersionKey "LegalCopyright" "Copyright (c) 2026 RealWhyKnot"

!macro GuardRunning
	${Do}
		nsExec::ExecToStack '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -Command "if (@(Get-Process -Name MultiWindowShare -ErrorAction SilentlyContinue | Where-Object { $$_.SessionId -eq (Get-Process -Id $$PID).SessionId }).Count -gt 0) { exit 0 } else { exit 1 }"'
		Pop $0
		Pop $1
		${If} $0 <> 0
			${Break}
		${EndIf}
		${If} ${Silent}
			SetErrorLevel 5
			Quit
		${EndIf}
		MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "${APPNAME} is running. Close it, then try again." IDRETRY +2
		Quit
	${Loop}
!macroend

Function .onInit
	!insertmacro GuardRunning
FunctionEnd

Function un.onInit
	!insertmacro GuardRunning
FunctionEnd

Section "Install"
	ReadRegStr $0 HKCU "${ARPKEY}" "InstallLocation"
	${If} $0 != ""
	${AndIf} $0 != $INSTDIR
	${AndIf} ${FileExists} "$0\${UNINSTALLER}"
		DetailPrint "Removing the previous version from $0"
		ExecWait '"$0\${UNINSTALLER}" /S _?=$0' $1
		${If} $1 != 0
			DetailPrint "The previous uninstaller returned $1"
		${EndIf}
		Delete "$0\${UNINSTALLER}"
		RMDir "$0"
	${EndIf}

	SetOutPath "$INSTDIR"
	File "${PAYLOAD}\${EXENAME}"
	File "${PAYLOAD}\LICENSE"
	WriteUninstaller "$INSTDIR\${UNINSTALLER}"
	CreateShortcut "$SMPROGRAMS\${APPNAME}.lnk" "$INSTDIR\${EXENAME}"

	WriteRegStr HKCU "${ARPKEY}" "DisplayName" "${APPNAME}"
	WriteRegStr HKCU "${ARPKEY}" "DisplayVersion" "${VERSION}"
	WriteRegStr HKCU "${ARPKEY}" "DisplayIcon" "$INSTDIR\${EXENAME}"
	WriteRegStr HKCU "${ARPKEY}" "Publisher" "RealWhyKnot"
	WriteRegStr HKCU "${ARPKEY}" "InstallLocation" "$INSTDIR"
	WriteRegStr HKCU "${ARPKEY}" "UninstallString" '"$INSTDIR\${UNINSTALLER}"'
	WriteRegStr HKCU "${ARPKEY}" "QuietUninstallString" '"$INSTDIR\${UNINSTALLER}" /S'
	WriteRegStr HKCU "${ARPKEY}" "URLInfoAbout" "https://github.com/RealWhyKnot/MultiWindowShare"
	WriteRegDWORD HKCU "${ARPKEY}" "NoModify" 1
	WriteRegDWORD HKCU "${ARPKEY}" "NoRepair" 1
	${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
	WriteRegDWORD HKCU "${ARPKEY}" "EstimatedSize" $0
SectionEnd

Section "Uninstall"
	Delete "$SMPROGRAMS\${APPNAME}.lnk"
	DeleteRegKey HKCU "${ARPKEY}"
	Delete "$INSTDIR\${EXENAME}"
	Delete "$INSTDIR\LICENSE"
	Delete "$INSTDIR\${UNINSTALLER}"
	RMDir "$INSTDIR"

	${IfNot} ${Silent}
		MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Also delete your MultiWindowShare settings?$\r$\n$\r$\n${DATADIR}" IDNO keep_data
		RMDir /r "${DATADIR}"
		keep_data:
	${EndIf}
SectionEnd
