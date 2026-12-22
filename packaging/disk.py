# The disk for the Mac: a window where Khana is dragged to Applications. Read by dmgbuild:
# dmgbuild -s packaging/disk.py -D app=dist/Khana.app Khana dist/Khana.dmg
files = [defines["app"]]  # noqa: F821, dmgbuild sets it
symlinks = {"Applications": "/Applications"}
icon = "assets/logo/macos/icon.icns"
background = "packaging/window.png"
window_rect = ((240, 240), (640, 440))
icon_size = 128
text_size = 13
icon_locations = {"Khana.app": (160, 208), "Applications": (480, 208)}
