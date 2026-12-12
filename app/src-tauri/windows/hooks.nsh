; Vulkan offers a registered layer to every Vulkan program, so it must not outlive the app.
!macro NSIS_HOOK_PREUNINSTALL
  DeleteRegValue HKCU "SOFTWARE\Khronos\Vulkan\ImplicitLayers" "$LOCALAPPDATA\app.crystoleum.desktop\vulkan\crystoleum_overlay.json"
  RMDir /r "$LOCALAPPDATA\app.crystoleum.desktop\vulkan"
!macroend
