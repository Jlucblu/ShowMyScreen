CC      := xcrun clang
SDK_IOS ?= $(abspath ../toolchain/iPhoneOS14.5.sdk)
BUILD   := build
OPUS    := ../third_party/opus
CFLAGS  := -fobjc-arc -O2 -g -Wall -Wno-unused-parameter -Icommon -I../third_party/monocypher -I$(OPUS)/include -Werror=unguarded-availability
MONO    := ../third_party/monocypher
COMMON_SRC := common/IPDClient.m common/IPDAudioPlayer.m common/IPDSecure.m common/IPDReassembly.c \
              common/IPDInput.c common/IPDAudioDecode.c common/IPDJitter.c common/IPDDial.c common/IPDDialTicket.c common/IPDEarlyReply.c common/IPDUdpWatch.c common/IPDLayerWatch.c common/IPDStallWatch.c common/IPDDevice.c common/IPDCompat.m $(MONO)/monocypher.c
DEPS       := $(COMMON_SRC) $(wildcard common/*.h) $(MONO)/monocypher.h
IOS_SRC    := ios/main.m ios/IPDTouchMouse.m ios/IPDHostPicker.m ios/IPDKeyboard.m \
              ios/IPDIcons.c ios/IPDSleepTimer.c ios/IPDCharKeys.c ios/IPDZoom.c ios/IPDPanel.c ios/IPDPower.c ios/IPDPowerRead.c ios/IPDFloatingPanel.m ios/IPDStatsLine.c ios/IPDMenuViews.m ios/IPDAlert.m ios/IPDAddress.c
APP     := $(BUILD)/ios/Payload/IPadDisplay.app
# DEV=1: a test build of the app (a two-minute disconnect timer; About says "test"). Changing it rebuilds the app.
DEV     ?=
DEV_STAMP := $(BUILD)/ios/.dev
$(shell mkdir -p $(BUILD)/ios; [ "$$(cat $(DEV_STAMP) 2>/dev/null)" = "dev=$(DEV)" ] || echo "dev=$(DEV)" > $(DEV_STAMP))

all: ios viewer

# --- libopus (vendored, third_party/opus): system audio from the host; built once per target ---
OPUS_SRC := $(wildcard $(OPUS)/src/*.c $(OPUS)/celt/*.c $(OPUS)/silk/*.c $(OPUS)/silk/float/*.c)
OPUS_DEF := -O2 -w -DOPUS_BUILD -DUSE_ALLOCA -DHAVE_LRINTF -DHAVE_LRINT -I$(OPUS)/include -I$(OPUS)/celt -I$(OPUS)/silk -I$(OPUS)/silk/float -I$(OPUS)/src
# one app for iOS 9.3 and later: armv7 runs on the iPad 2, mini and 3 (A5), armv7s on the iPad 4 (A6X)
IOS_T    := -arch armv7 -arch armv7s -miphoneos-version-min=9.3 -isysroot $(SDK_IOS)
MAC_T    := -target $(shell uname -m)-apple-macos12.0

$(BUILD)/ios/opus/%.o: $(OPUS)/%.c Makefile
	@mkdir -p $(dir $@)
	@$(CC) $(IOS_T) $(OPUS_DEF) -c $< -o $@
$(BUILD)/mac/opus/%.o: $(OPUS)/%.c
	@mkdir -p $(dir $@)
	@$(CC) $(MAC_T) $(OPUS_DEF) -c $< -o $@
$(BUILD)/ios/libopus.a: $(OPUS_SRC:$(OPUS)/%.c=$(BUILD)/ios/opus/%.o)
	xcrun libtool -static -o $@ $^
$(BUILD)/mac/libopus.a: $(OPUS_SRC:$(OPUS)/%.c=$(BUILD)/mac/opus/%.o)
	xcrun libtool -static -o $@ $^

# --- iPad (32-bit, iOS 9.3 and later) ---
ios: $(BUILD)/IPadDisplay.ipa

ICON_STAMP := $(BUILD)/ios/.icons

# icons are drawn by a script (vector → PNG for every size)
$(ICON_STAMP): ios/icon/make_icon.swift
	@mkdir -p $(APP)
	xcrun swift ios/icon/make_icon.swift $(APP)
	@touch $@

$(APP)/IPadDisplay: Makefile $(DEV_STAMP) $(IOS_SRC) $(wildcard ios/*.h) $(DEPS) $(BUILD)/ios/libopus.a
	@mkdir -p $(APP)
	$(CC) $(IOS_T) $(CFLAGS) $(if $(filter 1,$(DEV)),-DIPD_DEV) -Iios $(IOS_SRC) $(COMMON_SRC) $(BUILD)/ios/libopus.a -o $@ \
		-framework UIKit -framework Foundation -framework AVFoundation -framework CoreMedia -framework QuartzCore -framework CoreGraphics -framework CoreText -framework AudioToolbox

$(APP)/Info.plist: ios/Info.plist
	@mkdir -p $(APP)
	plutil -convert binary1 -o $@ $<

STRINGS := $(APP)/en.lproj/Localizable.strings $(APP)/ru.lproj/Localizable.strings

$(APP)/%.lproj/Localizable.strings: ios/%.lproj/Localizable.strings
	@mkdir -p $(dir $@)
	plutil -convert binary1 -o $@ $<

$(BUILD)/IPadDisplay.ipa: $(APP)/IPadDisplay $(APP)/Info.plist $(ICON_STAMP) $(STRINGS)
	@if command -v ldid >/dev/null; then ldid -S $(APP)/IPadDisplay; else echo "warning: ldid not found, binary is not fake-signed"; fi
	rm -rf $(APP)/IPadDisplay.dSYM
	cd $(BUILD)/ios && rm -f ../IPadDisplay.ipa && zip -qr ../IPadDisplay.ipa Payload
	sh tests/check_ipa.sh $@

# --- install over SSH (jailbroken iPad with OpenSSH + appinst) ---
# Point IPAD_SSH at your device: make install-ssh IPAD_SSH=root@<ipad-ip>
# or put "IPAD_SSH = root@<ipad-ip>" in client/install-ssh.local (git-ignored).
-include install-ssh.local
IPAD_SSH  ?= root@your-ipad
IPAD_PORT ?= 22
SSH_OPTS  := -q -o BatchMode=yes -o ConnectTimeout=10

install-ssh: $(BUILD)/IPadDisplay.ipa
	scp -O $(SSH_OPTS) -P $(IPAD_PORT) $< $(IPAD_SSH):/var/mobile/Downloads/IPadDisplay.ipa
	ssh $(SSH_OPTS) -p $(IPAD_PORT) $(IPAD_SSH) appinst /var/mobile/Downloads/IPadDisplay.ipa

# --- decode time of the iPad (backlog 10.1): a command-line tool to run over SSH, see tools/decode_bench.m ---
decode-bench: $(BUILD)/decode-bench
$(BUILD)/decode-bench: Makefile tools/decode_bench.m tools/decode_stats.c tools/decode_stats.h
	@mkdir -p $(BUILD)
	$(CC) $(IOS_T) -fobjc-arc -O2 -Wall -Itools tools/decode_bench.m tools/decode_stats.c -o $@ -framework Foundation -framework VideoToolbox -framework CoreMedia -framework CoreVideo
	@if command -v ldid >/dev/null; then ldid -S $@; fi

# --- the client's icons rendered on the Mac, to look at them: build/icons.png ---
icons-preview: ios/IPDIcons.c ios/IPDIcons.h tests/icons_preview.c
	@mkdir -p $(BUILD)
	xcrun clang -std=c11 -Wall -Wextra -Iios tests/icons_preview.c ios/IPDIcons.c -framework CoreGraphics -framework CoreText -framework ImageIO -framework CoreFoundation -o $(BUILD)/icons_preview
	$(BUILD)/icons_preview $(BUILD)/icons.png

# --- the menu's pages rendered on the Mac by the same code (Mac Catalyst): build/menu-*.png ---
LANG_UI  ?= ru
CATALYST := -target $(shell uname -m)-apple-ios15.0-macabi -isysroot $(shell xcrun --sdk macosx --show-sdk-path) -iframework $(shell xcrun --sdk macosx --show-sdk-path)/System/iOSSupport/System/Library/Frameworks
PREVIEW  := $(BUILD)/MenuPreview.app/Contents
PREVIEW_SRC := tools/menu_preview.m ios/IPDHostPicker.m ios/IPDMenuViews.m ios/IPDAlert.m ios/IPDStatsLine.c ios/IPDAddress.c ios/IPDSleepTimer.c ios/IPDIcons.c common/IPDSecure.m
menu-preview: $(PREVIEW_SRC) $(wildcard ios/*.h) ios/ru.lproj/Localizable.strings ios/en.lproj/Localizable.strings
	@mkdir -p $(PREVIEW)/MacOS $(PREVIEW)/Resources $(BUILD)/preview-home
	cp -R ios/ru.lproj ios/en.lproj $(PREVIEW)/Resources/
	plutil -replace CFBundleIdentifier -string local.ipad-display.menu-preview -o $(PREVIEW)/Info.plist ios/Info.plist
	plutil -replace CFBundleExecutable -string preview $(PREVIEW)/Info.plist
	plutil -remove UIRequiredDeviceCapabilities $(PREVIEW)/Info.plist
	$(CC) $(CATALYST) -fobjc-arc -g -Wall -Wno-deprecated-declarations -Icommon -Iios -I$(MONO) $(PREVIEW_SRC) $(MONO)/monocypher.c -o $(PREVIEW)/MacOS/preview -framework UIKit -framework Foundation -framework CoreGraphics -framework CoreText -framework QuartzCore
	codesign -s - -f $(BUILD)/MenuPreview.app
	CFFIXED_USER_HOME=$(abspath $(BUILD))/preview-home OUT=$(abspath $(BUILD)) $(PREVIEW)/MacOS/preview -AppleLanguages "($(LANG_UI))" -AppleLocale $(LANG_UI)

# --- test receiver for the Mac ---
viewer: $(BUILD)/ipd-viewer

$(BUILD)/ipd-viewer: macos-viewer/main.m $(DEPS) $(BUILD)/mac/libopus.a
	@mkdir -p $(BUILD)
	$(CC) $(MAC_T) $(CFLAGS) macos-viewer/main.m $(COMMON_SRC) $(BUILD)/mac/libopus.a -o $@ \
		-framework Cocoa -framework AVFoundation -framework CoreMedia -framework QuartzCore -framework AudioToolbox

# --- tests (on the Mac, under AddressSanitizer + UBSan; ASan reports exit with 86) ---
TEST_FLAGS := -std=c11 -O1 -g -Wall -Wextra -Wno-unused-parameter -Icommon -fsanitize=address,undefined -fno-sanitize-recover=all -fno-omit-frame-pointer

test: $(BUILD)/test_statsline $(BUILD)/test_address $(BUILD)/test_trusted $(BUILD)/test_power $(BUILD)/test_compat $(BUILD)/test_device $(BUILD)/test_decodestats $(BUILD)/test_layerwatch $(BUILD)/test_stallwatch $(BUILD)/test_udpwatch $(BUILD)/test_charkeys $(BUILD)/test_reassembly $(BUILD)/test_input $(BUILD)/test_seal $(BUILD)/test_audio $(BUILD)/test_jitter $(BUILD)/test_icons $(BUILD)/test_dial $(BUILD)/test_dialticket $(BUILD)/test_earlyreply $(BUILD)/test_forgotten $(BUILD)/test_ended $(BUILD)/test_sleep $(BUILD)/test_zoom $(BUILD)/test_panel
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_reassembly $(T)
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_input
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_audio
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_jitter
	$(BUILD)/test_seal
	$(BUILD)/test_compat
	$(BUILD)/test_icons
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_dial
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_dialticket
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_earlyreply
	@mkdir -p $(BUILD)/test-home
	CFFIXED_USER_HOME=$(abspath $(BUILD))/test-home $(BUILD)/test_forgotten
	CFFIXED_USER_HOME=$(abspath $(BUILD))/test-home $(BUILD)/test_ended
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_statsline
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_address
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_trusted
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_power
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_device
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_sleep
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_charkeys
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_udpwatch
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_layerwatch
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_stallwatch
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_decodestats
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_zoom
	ASAN_OPTIONS=exitcode=86:detect_leaks=0 $(BUILD)/test_panel

$(BUILD)/test_address: tests/test_address.c ios/IPDAddress.c ios/IPDAddress.h
	@mkdir -p $(BUILD)
	$(CC) -O1 -g -Wall -Iios tests/test_address.c ios/IPDAddress.c -o $@

$(BUILD)/test_trusted: tests/test_trusted.m common/IPDSecure.m common/IPDSecure.h
	@mkdir -p $(BUILD)
	$(CC) -fobjc-arc -O1 -g -Wall -Icommon -I$(MONO) tests/test_trusted.m common/IPDSecure.m $(MONO)/monocypher.c -framework Foundation -o $@

$(BUILD)/test_seal: tests/test_seal.m common/IPDSecure.m common/IPDSecure.h
	@mkdir -p $(BUILD)
	$(CC) -fobjc-arc -O1 -g -Wall -Icommon -I$(MONO) tests/test_seal.m common/IPDSecure.m $(MONO)/monocypher.c -framework Foundation -o $@

$(BUILD)/test_audio: tests/test_audio.c common/IPDAudioDecode.c common/IPDAudioDecode.h $(BUILD)/mac/libopus.a
	@mkdir -p $(BUILD)
	$(CC) $(TEST_FLAGS) -I$(OPUS)/include tests/test_audio.c common/IPDAudioDecode.c $(BUILD)/mac/libopus.a -o $@

$(BUILD)/test_statsline: tests/test_statsline.c ios/IPDStatsLine.c ios/IPDStatsLine.h
	@mkdir -p $(BUILD)
	$(CC) $(TEST_FLAGS) -Iios tests/test_statsline.c ios/IPDStatsLine.c -o $@

$(BUILD)/test_power: tests/test_power.c ios/IPDPower.c ios/IPDPower.h
	@mkdir -p $(BUILD)
	$(CC) $(TEST_FLAGS) -Iios tests/test_power.c ios/IPDPower.c -o $@

$(BUILD)/test_compat: tests/test_compat.m common/IPDCompat.m common/IPDCompat.h
	@mkdir -p $(BUILD)
	$(CC) -fobjc-arc -O1 -g -Wall -Icommon -fsanitize=address,undefined tests/test_compat.m common/IPDCompat.m -framework Foundation -o $@

$(BUILD)/test_device: tests/test_device.c common/IPDDevice.c common/IPDDevice.h
	@mkdir -p $(BUILD)
	$(CC) $(TEST_FLAGS) tests/test_device.c common/IPDDevice.c -o $@

$(BUILD)/test_dialticket: tests/test_dialticket.c common/IPDDialTicket.c common/IPDDialTicket.h
	@mkdir -p $(BUILD)
	$(CC) $(TEST_FLAGS) tests/test_dialticket.c common/IPDDialTicket.c -o $@
$(BUILD)/test_earlyreply: tests/test_earlyreply.c common/IPDEarlyReply.c common/IPDEarlyReply.h
	@mkdir -p $(BUILD)
	$(CC) $(TEST_FLAGS) tests/test_earlyreply.c common/IPDEarlyReply.c -o $@

$(BUILD)/test_forgotten: tests/test_forgotten.m $(DEPS) $(BUILD)/mac/libopus.a
	@mkdir -p $(BUILD)
	$(CC) $(MAC_T) $(CFLAGS) tests/test_forgotten.m $(COMMON_SRC) $(BUILD)/mac/libopus.a -o $@ \
		-framework Foundation -framework AVFoundation -framework CoreMedia -framework QuartzCore -framework AudioToolbox

$(BUILD)/test_ended: tests/test_ended.m $(DEPS) $(BUILD)/mac/libopus.a
	@mkdir -p $(BUILD)
	$(CC) $(MAC_T) $(CFLAGS) tests/test_ended.m $(COMMON_SRC) $(BUILD)/mac/libopus.a -o $@ \
		-framework Foundation -framework AVFoundation -framework CoreMedia -framework QuartzCore -framework AudioToolbox

$(BUILD)/test_dial: tests/test_dial.c common/IPDDial.c common/IPDDial.h
	@mkdir -p $(BUILD)
	$(CC) $(TEST_FLAGS) tests/test_dial.c common/IPDDial.c -o $@

$(BUILD)/test_decodestats: tests/test_decodestats.c tools/decode_stats.c tools/decode_stats.h
	@mkdir -p $(BUILD)
	$(CC) $(TEST_FLAGS) -Itools tests/test_decodestats.c tools/decode_stats.c -o $@

$(BUILD)/test_layerwatch: tests/test_layerwatch.c common/IPDLayerWatch.c common/IPDLayerWatch.h
	@mkdir -p $(BUILD)
	$(CC) $(TEST_FLAGS) tests/test_layerwatch.c common/IPDLayerWatch.c -o $@

$(BUILD)/test_stallwatch: tests/test_stallwatch.c common/IPDStallWatch.c common/IPDStallWatch.h
	@mkdir -p $(BUILD)
	$(CC) $(TEST_FLAGS) tests/test_stallwatch.c common/IPDStallWatch.c -o $@

$(BUILD)/test_udpwatch: tests/test_udpwatch.c common/IPDUdpWatch.c common/IPDUdpWatch.h
	@mkdir -p $(BUILD)
	$(CC) $(TEST_FLAGS) tests/test_udpwatch.c common/IPDUdpWatch.c -o $@

$(BUILD)/test_panel: tests/test_panel.c ios/IPDPanel.c ios/IPDPanel.h
	@mkdir -p $(BUILD)
	$(CC) $(TEST_FLAGS) -Iios tests/test_panel.c ios/IPDPanel.c -o $@

$(BUILD)/test_zoom: tests/test_zoom.c ios/IPDZoom.c ios/IPDZoom.h
	@mkdir -p $(BUILD)
	$(CC) $(TEST_FLAGS) -Iios tests/test_zoom.c ios/IPDZoom.c -o $@

$(BUILD)/test_charkeys: tests/test_charkeys.c ios/IPDCharKeys.c ios/IPDCharKeys.h
	@mkdir -p $(BUILD)
	$(CC) $(TEST_FLAGS) -Iios tests/test_charkeys.c ios/IPDCharKeys.c -o $@

$(BUILD)/test_sleep: tests/test_sleep.c ios/IPDSleepTimer.c ios/IPDSleepTimer.h
	@mkdir -p $(BUILD)
	$(CC) $(TEST_FLAGS) -Iios tests/test_sleep.c ios/IPDSleepTimer.c -o $@

$(BUILD)/test_icons: tests/test_icons.c ios/IPDIcons.c ios/IPDIcons.h
	@mkdir -p $(BUILD)
	$(CC) -std=c11 -O1 -g -Wall -Iios tests/test_icons.c ios/IPDIcons.c -framework CoreGraphics -framework CoreText -framework CoreFoundation -o $@

$(BUILD)/test_jitter: tests/test_jitter.c common/IPDJitter.c common/IPDJitter.h
	@mkdir -p $(BUILD)
	$(CC) $(TEST_FLAGS) tests/test_jitter.c common/IPDJitter.c -o $@

$(BUILD)/test_input: tests/test_input.c common/IPDInput.c common/IPDInput.h
	@mkdir -p $(BUILD)
	$(CC) $(TEST_FLAGS) tests/test_input.c common/IPDInput.c -o $@

$(BUILD)/test_reassembly: tests/test_reassembly.c common/IPDReassembly.c common/IPDReassembly.h
	@mkdir -p $(BUILD)
	$(CC) $(TEST_FLAGS) tests/test_reassembly.c common/IPDReassembly.c -o $@

clean:
	rm -rf $(BUILD)

.PHONY: all ios viewer clean install-ssh test icons-preview menu-preview decode-bench
