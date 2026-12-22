; Remove the old nested pdfium layout left by earlier 1.3.11 installers.
!macro RemoveLegacyPdfiumResources
  Delete "$INSTDIR\resources\pdfium\.pdfium-stamp"
  Delete "$INSTDIR\resources\pdfium\README.md"
  Delete "$INSTDIR\resources\pdfium\pdfium.dll"
  RMDir "$INSTDIR\resources\pdfium"
  RMDir "$INSTDIR\resources"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro RemoveLegacyPdfiumResources
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro RemoveLegacyPdfiumResources
!macroend
