; NoteBoard NSIS Hooks
; Keep association names compatible with previous Tauri installers.

Var NBExistingInstall

; The modern updater already runs silently. Older clients can launch this
; same package with no arguments, just like opening it from Downloads.
; MUI calls this after Tauri resolves $INSTDIR, before any maintenance page.
!define MUI_CUSTOMFUNCTION_GUIINIT NBUpgradeExistingInstall
Function NBUpgradeExistingInstall
  ReadRegStr $0 HKCU "Software\crazyfigure\NoteBoard" ""
  StrCmp $0 "" done
  StrCmp $0 $INSTDIR 0 done
  ReadRegStr $1 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\NoteBoard" "UninstallString"
  StrCmp $1 '"$INSTDIR\uninstall.exe"' 0 done
  IfFileExists "$INSTDIR\uninstall.exe" 0 done

  ; Retain the normal UI for first install, repair, downgrade and unknown
  ; versions. Compare numeric Windows versions, not localized display strings.
  ClearErrors
  ${GetFileVersion} "$INSTDIR\noteboard.exe" $1
  IfErrors done
  ${GetFileVersion} "$EXEPATH" $2
  IfErrors done
  ${VersionCompare} $2 $1 $3
  StrCmp $3 1 0 done

  ; Reuse the silent update entry point, including its running-app guard.
  ; /S bypasses .onGUIInit and /D must be last, without surrounding quotes.
  retry:
    Banner::show /NOUNLOAD "正在更新 NoteBoard…"
    ClearErrors
    ExecWait '"$EXEPATH" /S /UPDATE /NS /R /D=$INSTDIR' $0
    IfErrors 0 +2
      StrCpy $0 1
    Banner::destroy
    StrCmp $0 0 finish
    StrCmp $0 1618 0 failed
    MessageBox MB_RETRYCANCEL|MB_ICONINFORMATION "请先保存文档并关闭 NoteBoard，然后重试更新。" IDRETRY retry
    Goto finish
  failed:
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "NoteBoard 更新未完成（错误 $0）。" IDRETRY retry
  finish:
    SetErrorLevel $0
    Quit
  done:
FunctionEnd

!macro NSIS_HOOK_PREINSTALL
  ; A freshly opened NoteBoard session takes precedence over an unattended
  ; upgrade. The stock silent installer would terminate it by process name.
  ${If} ${Silent}
  ${AndIf} $UpdateMode = 1
    nsis_tauri_utils::FindProcessCurrentUser "${MAINBINARYNAME}.exe"
    Pop $R0
    ${If} $R0 = 0
      SetErrorLevel 1618
      Quit
    ${EndIf}
  ${EndIf}
  ReadRegStr $R0 HKCU "${UNINSTKEY}" "UninstallString"
  StrCpy $NBExistingInstall 0
  ${If} $UpdateMode = 1
  ${OrIf} $R0 != ""
    StrCpy $NBExistingInstall 1
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; 清理旧版内置更新器遗留的批处理，防止卸载旧版并安装完成后再次启动 NoteBoard
  ; 仅处理系统临时目录中的更新脚本，不触碰 %APPDATA%\NoteBoard 用户数据
  Delete "$TEMP\NoteBoard-updates\apply_update.cmd"

  !insertmacro NB_ASSOCIATIONS "Install"

  ; 注册应用程序
  WriteRegStr HKCU "Software\Classes\Applications\NoteBoard.exe" "" "NoteBoard"
  WriteRegStr HKCU "Software\Classes\Applications\NoteBoard.exe\shell\open\command" "" '"$INSTDIR\NoteBoard.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\Applications\NoteBoard.exe" "FriendlyAppName" "NoteBoard"
  WriteRegStr HKCU "Software\Classes\Applications\NoteBoard.exe" "SupportedTypes" ".md;.markdown;.txt;.json;.yaml;.yml;.sql;.js;.ts;.py;.rs;.go;.java;.c;.cpp;.cs;.sh;.css;.xml;.html;.excalidraw"
  WriteRegStr HKCU "Software\Classes\Applications\NoteBoard.exe\SupportedTypes" ".nb" ""
  WriteRegStr HKCU "Software\Classes\Applications\NoteBoard.exe\SupportedTypes" ".nbdoc" ""
  WriteRegStr HKCU "Software\Classes\Applications\NoteBoard.exe\SupportedTypes" ".pdf" ""
  WriteRegStr HKCU "Software\Classes\NoteBoard.PDF" "" "PDF 文档"
  WriteRegStr HKCU "Software\Classes\NoteBoard.PDF\shell\open\command" "" '"$INSTDIR\NoteBoard.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\.pdf\OpenWithProgids" "NoteBoard.PDF" ""

  ; .nb is shared with Wolfram. Preserve the merged system/user default;
  ; Windows UserChoice is deliberately never modified.
  ReadRegStr $R0 HKCR ".nb" ""
  ${If} $R0 == ""
    WriteRegStr HKCU "Software\Classes\.nb" "" "NoteBoard.Document"
  ${EndIf}
  WriteRegStr HKCU "Software\Classes\.nb\OpenWithProgids" "NoteBoard.Document" ""
  WriteRegStr HKCU "Software\Classes\.nbdoc\OpenWithProgids" "NoteBoard.Document" ""
  !insertmacro NB_DOCUMENT_CONTEXT "nb"
  !insertmacro NB_DOCUMENT_CONTEXT "nbdoc"

  ; Tauri's update mode leaves existing shortcuts intact. Give NoteBoard-owned
  ; shortcuts a dedicated icon path and repair desktop links made by Codex's
  ; LocalCache installer so they launch this installation.
  !insertmacro NB_REPAIR_SHORTCUT "$DESKTOP\${PRODUCTNAME}.lnk"
  !insertmacro NB_REPAIR_SHORTCUT "$SMPROGRAMS\${PRODUCTNAME}.lnk"
  ${If} $AppStartMenuFolder != ""
    !insertmacro NB_REPAIR_SHORTCUT "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk"
  ${EndIf}

  ; 刷新 Shell 缓存
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0x1000, i 0, i 0)'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  !insertmacro NB_ASSOCIATIONS "Uninstall"

  DeleteRegKey HKCU "Software\Classes\Applications\NoteBoard.exe"
  ReadRegStr $R0 HKCU "Software\Classes\.nb" ""
  ${If} $R0 == "NoteBoard.Document"
    DeleteRegValue HKCU "Software\Classes\.nb" ""
  ${EndIf}
  DeleteRegValue HKCU "Software\Classes\.nb\OpenWithProgids" "NoteBoard.Document"
  DeleteRegValue HKCU "Software\Classes\.pdf\OpenWithProgids" "NoteBoard.PDF"
  DeleteRegKey HKCU "Software\Classes\NoteBoard.PDF"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.nb\shell\NoteBoard.Open"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.nbdoc\shell\NoteBoard.Open"

  ; 刷新 Shell 缓存
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0x1000, i 0, i 0)'
!macroend

!macro NB_ASSOCIATIONS ACTION
  !insertmacro NB_ASSOCIATION_CLASS "${ACTION}" "Document" "NoteBoard 文档"
  !insertmacro NB_ASSOCIATION_CLASS "${ACTION}" "Markdown" "NoteBoard Markdown 笔记"
  !insertmacro NB_ASSOCIATION_CLASS "${ACTION}" "Text" "NoteBoard 文本文件"
  !insertmacro NB_ASSOCIATION_CLASS "${ACTION}" "Sql" "NoteBoard SQL 文件"
  !insertmacro NB_ASSOCIATION_CLASS "${ACTION}" "Json" "NoteBoard JSON 文件"
  !insertmacro NB_ASSOCIATION_CLASS "${ACTION}" "Yaml" "NoteBoard YAML 文件"
  !insertmacro NB_ASSOCIATION_CLASS "${ACTION}" "Xml" "NoteBoard XML 文件"
  !insertmacro NB_ASSOCIATION_CLASS "${ACTION}" "Board" "NoteBoard 画板"
  !insertmacro NB_ASSOCIATION_CLASS "${ACTION}" "Image" "NoteBoard 图片"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "nbdoc" "Document"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "md" "Markdown"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "markdown" "Markdown"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "txt" "Text"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "sql" "Sql"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "json" "Json"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "yaml" "Yaml"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "yml" "Yaml"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "xml" "Xml"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "excalidraw" "Board"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "board" "Board"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "canvas" "Board"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "png" "Image"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "jpg" "Image"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "jpeg" "Image"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "gif" "Image"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "webp" "Image"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "ico" "Image"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "svg" "Image"
  !insertmacro NB_ASSOCIATION_EXTENSION "${ACTION}" "bmp" "Image"
!macroend

!macro NB_ASSOCIATION_CLASS ACTION CLASS DESCRIPTION
  !if "${ACTION}" == "Install"
    WriteRegStr HKCU "Software\Classes\NoteBoard.${CLASS}" "" "${DESCRIPTION}"
    WriteRegStr HKCU "Software\Classes\NoteBoard.${CLASS}\DefaultIcon" "" '"$INSTDIR\${MAINBINARYNAME}.exe",0'
    WriteRegStr HKCU "Software\Classes\NoteBoard.${CLASS}\shell" "" "open"
    WriteRegStr HKCU "Software\Classes\NoteBoard.${CLASS}\shell\open" "" "Open with ${PRODUCTNAME}"
    WriteRegStr HKCU "Software\Classes\NoteBoard.${CLASS}\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'
  !else
    DeleteRegKey HKCU "Software\Classes\NoteBoard.${CLASS}"
  !endif
!macroend

!macro NB_ASSOCIATION_EXTENSION ACTION EXT CLASS
  !if "${ACTION}" == "Install"
    ReadRegStr $R0 HKCU "Software\Classes\.${EXT}" ""
    ${If} $R0 != "NoteBoard.${CLASS}"
      ReadRegStr $R1 HKCR ".${EXT}" ""
      ${If} $NBExistingInstall = 0
      ${OrIf} $R1 == ""
        WriteRegStr HKCU "Software\Classes\.${EXT}" "NoteBoard.${CLASS}_backup" "$R0"
        WriteRegStr HKCU "Software\Classes\.${EXT}" "" "NoteBoard.${CLASS}"
      ${EndIf}
    ${EndIf}
    WriteRegStr HKCU "Software\Classes\.${EXT}\OpenWithProgids" "NoteBoard.${CLASS}" ""
  !else
    ReadRegStr $R0 HKCU "Software\Classes\.${EXT}" ""
    ${If} $R0 == "NoteBoard.${CLASS}"
      ReadRegStr $R1 HKCU "Software\Classes\.${EXT}" "NoteBoard.${CLASS}_backup"
      ${If} $R1 == ""
      ${OrIf} $R1 == "NoteBoard.${CLASS}"
        DeleteRegValue HKCU "Software\Classes\.${EXT}" ""
      ${Else}
        WriteRegStr HKCU "Software\Classes\.${EXT}" "" "$R1"
      ${EndIf}
    ${EndIf}
    DeleteRegValue HKCU "Software\Classes\.${EXT}" "NoteBoard.${CLASS}_backup"
    DeleteRegValue HKCU "Software\Classes\.${EXT}\OpenWithProgids" "NoteBoard.${CLASS}"
  !endif
  ; Previous installers wrote this value without a matching ProgID.
  DeleteRegValue HKCU "Software\Classes\.${EXT}\OpenWithProgids" "NoteBoard"
!macroend

!macro NB_DOCUMENT_CONTEXT EXT
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.${EXT}\shell\NoteBoard.Open" "" "用 NoteBoard 打开"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.${EXT}\shell\NoteBoard.Open" "Icon" "$INSTDIR\NoteBoard.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.${EXT}\shell\NoteBoard.Open\command" "" '"$INSTDIR\NoteBoard.exe" "%1"'
!macroend

!macro NB_REPAIR_SHORTCUT SHORTCUT
  ${If} ${FileExists} "${SHORTCUT}"
    !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 .r6
    ${If} $6 >= 0
    ${AndIf} $0 P<> 0
      ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r1).r6'
      ${If} $6 >= 0
      ${AndIf} $1 P<> 0
        ${IPersistFile::Load} $1 '("${SHORTCUT}", ${STGM_READWRITE}).r6'
        ${If} $6 >= 0
          ; A t output parameter allocates its own NSIS string buffer. Keep
          ; the returned path in $2; no System::Alloc/System::Free is needed.
          ${IShellLink::GetPath} $0 '(.r2, ${NSIS_MAX_STRLEN}, 0, ${SLGP_RAWPATH}).r6'
          ${If} $6 >= 0
            StrCpy $5 0
            ${If} $2 == "$INSTDIR\${MAINBINARYNAME}.exe"
              StrCpy $5 1
            ${Else}
              ; Only migrate NoteBoard links that point into a packaged app's
              ; LocalCache. Do not take over unrelated shortcuts with this name.
              StrLen $3 "$LOCALAPPDATA\Packages\"
              StrCpy $4 $2 $3
              ${If} $4 == "$LOCALAPPDATA\Packages\"
                StrLen $3 "\LocalCache\Local\NoteBoard\${MAINBINARYNAME}.exe"
                IntOp $3 0 - $3
                StrCpy $4 $2 "" $3
                ${If} $4 == "\LocalCache\Local\NoteBoard\${MAINBINARYNAME}.exe"
                  ${IShellLink::SetPath} $0 '(w "$INSTDIR\${MAINBINARYNAME}.exe").r6'
                  ${If} $6 >= 0
                    StrCpy $5 1
                  ${EndIf}
                ${EndIf}
              ${EndIf}
            ${EndIf}
            ${If} $5 = 1
              ${IShellLink::SetIconLocation} $0 '(w "$INSTDIR\NoteBoard-white-pen.ico",0).r6'
              ${If} $6 >= 0
                ${IPersistFile::Save} $1 '("${SHORTCUT}",1).r6'
                ${If} $6 >= 0
                  ; Refresh this shortcut's shell view without disturbing
                  ; Explorer or the machine-wide icon cache.
                  System::Call 'shell32::SHChangeNotify(i 0x00002000, i 0x00001005, w "${SHORTCUT}", p 0)'
                ${EndIf}
              ${EndIf}
            ${EndIf}
          ${EndIf}
        ${EndIf}
        ${IUnknown::Release} $1 ""
      ${EndIf}
      ${IUnknown::Release} $0 ""
    ${EndIf}
  ${EndIf}
!macroend
