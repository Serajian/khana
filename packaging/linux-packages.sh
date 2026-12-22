#!/bin/sh
# Installs what a build needs on Debian and Ubuntu.
set -eu
sudo apt-get update -q
sudo apt-get install -qy --no-install-recommends \
    build-essential git pkg-config libfontconfig-dev libwayland-dev libxcb1-dev \
    libxkbcommon-dev libxkbcommon-x11-dev
