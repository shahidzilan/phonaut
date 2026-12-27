#!/bin/sh
# Applies 70-phonaut.rules right away instead of after the next start.
modprobe uinput || true
udevadm control --reload || true
udevadm trigger --subsystem-match=input --subsystem-match=misc || true
