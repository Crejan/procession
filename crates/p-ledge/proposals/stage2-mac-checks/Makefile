# Builds the throwaway program of the hand checks (README.md).
#
#   make             build sechecks and sechecks-other, print their code signatures
#   make keys        make the five keys of README.md section 4, and copy-keys
#   make clean       remove the binaries and the small files the checks write
#   make clean-keys  remove sechecks-keys and copy-keys (the keys are gone for good)
#
# For the checks K (README.md, section 8), which need a signing identity:
#   make kc SIGN_ID="..."          build and sign kcchecks and its two "other" programs
#   make kc-rebuild SIGN_ID="..."  the same program again with other bytes, same identity
#   make kc-bundle SIGN_ID="..." TEAM_ID=... PROFILE=...   way B: a bundle with the entitlement
#   make kc-clean                  remove what those built (not the keychain items)
# SIGN_ID is never guessed and no target lists identities: README.md says how to find it.
#
# No target signs anything with a key or raises Touch ID. `make keys` makes keys in the
# Secure Enclave; making a key raised no prompt when the owner ran it (check 0).
# The first compile on a machine takes five to six minutes and prints nothing:
# README.md, section 3.

SWIFTC ?= swiftc
# The flags of README.md, section 3. SWIFTFLAGS is for extras such as
# -module-cache-path <dir> in a session that cannot write the default cache.
SWIFTFLAGS ?=

.PHONY: all keys clean clean-keys kc kc-rebuild kc-bundle kc-bundle-rebuild kc-clean need-sign-id need-bundle-vars

all: sechecks sechecks-other
	codesign -dv ./sechecks 2>&1 | grep -E 'Identifier|Signature|TeamIdentifier'
	codesign -dv ./sechecks-other 2>&1 | grep -E 'Identifier|Signature|TeamIdentifier'

sechecks: sechecks.swift
	$(SWIFTC) -Onone $(SWIFTFLAGS) sechecks.swift -o sechecks

sechecks-other: sechecks.swift
	$(SWIFTC) -Onone -D OTHER $(SWIFTFLAGS) sechecks.swift -o sechecks-other

# Never overwrites a key: stops if either directory is there already.
keys: sechecks sechecks-other
	@if [ -e sechecks-keys ] || [ -e copy-keys ]; then \
		echo "sechecks-keys or copy-keys exists: nothing made. 'make clean-keys' removes them."; \
		exit 1; \
	fi
	./sechecks make plain    none         after-first-unlock
	./sechecks make locked   none         unlocked
	./sechecks make touch    biometry     unlocked
	./sechecks make touchpw  presence     unlocked
	./sechecks make touchset biometry-set unlocked
	cp -R sechecks-keys copy-keys

# What README.md section 5 lists, without the two key directories.
clean:
	rm -f sechecks sechecks-other touch.pub plain.pub msg msg2 msg.sig allowed

clean-keys:
	rm -rf sechecks-keys copy-keys

# ---------------------------------------------------------------------------
# The checks K: where a key's handle is kept (README.md, section 8).

# The code signing identity, as `security find-identity -v -p codesigning`
# prints it (run by the owner). Empty on purpose: there is no default.
SIGN_ID ?=
# The identifier kcchecks is signed under. The two other programs get this
# with an ending, so that they are other programs to the system.
KC_ID ?= de.procession.kcchecks
# Way B only: the team identifier (ten characters) and a provisioning profile
# that grants the keychain access group $(TEAM_ID).$(KC_ID).
TEAM_ID ?=
PROFILE ?=
KC_APP = KCChecks.app

need-sign-id:
	@if [ -z "$(SIGN_ID)" ]; then \
		echo 'SIGN_ID is not set. Find the name with: security find-identity -v -p codesigning'; \
		echo 'then: make kc SIGN_ID="Developer ID Application: ... (TEAMID)"'; \
		exit 1; \
	fi

# Way A. kcchecks: the owner's identity. kcchecks-other: ad-hoc, another
# signature altogether. kcchecks-sameteam: the owner's identity under another
# identifier.
kc: need-sign-id
	$(SWIFTC) -Onone $(SWIFTFLAGS) kcchecks.swift -o kcchecks
	codesign --force --options runtime --sign "$(SIGN_ID)" --identifier $(KC_ID) kcchecks
	$(SWIFTC) -Onone -D OTHER $(SWIFTFLAGS) kcchecks.swift -o kcchecks-other
	codesign --force --sign - --identifier $(KC_ID).other kcchecks-other
	$(SWIFTC) -Onone -D SAMETEAM $(SWIFTFLAGS) kcchecks.swift -o kcchecks-sameteam
	codesign --force --options runtime --sign "$(SIGN_ID)" --identifier $(KC_ID).sameteam kcchecks-sameteam
	codesign -dv ./kcchecks 2>&1 | grep -E 'Identifier|Authority=|Signature|TeamIdentifier'
	codesign -dv ./kcchecks-other 2>&1 | grep -E 'Identifier|Authority=|Signature|TeamIdentifier'
	codesign -dv ./kcchecks-sameteam 2>&1 | grep -E 'Identifier|Authority=|Signature|TeamIdentifier'

# The same program after an update: other bytes, same identity, same identifier.
kc-rebuild: need-sign-id
	$(SWIFTC) -Onone -D REBUILT $(SWIFTFLAGS) kcchecks.swift -o kcchecks
	codesign --force --options runtime --sign "$(SIGN_ID)" --identifier $(KC_ID) kcchecks
	codesign -dv ./kcchecks 2>&1 | grep -E 'Identifier|Authority=|Signature|TeamIdentifier|CDHash'

need-bundle-vars: need-sign-id
	@if [ -z "$(TEAM_ID)" ] || [ -z "$(PROFILE)" ]; then \
		echo 'Way B needs TEAM_ID (ten characters) and PROFILE (a .provisionprofile file): README.md, section 8.'; \
		exit 1; \
	fi
	@test -f "$(PROFILE)" || { echo "no such file: $(PROFILE)"; exit 1; }

# Way B: a bundle, because the entitlement needs a provisioning profile and a
# profile needs a bundle to lie in. KC_DEFINE is empty, or -D REBUILT.
KC_DEFINE ?=
kc-bundle: need-bundle-vars
	rm -rf $(KC_APP)
	mkdir -p $(KC_APP)/Contents/MacOS
	$(SWIFTC) -Onone $(KC_DEFINE) $(SWIFTFLAGS) kcchecks.swift -o $(KC_APP)/Contents/MacOS/kcchecks
	cp "$(PROFILE)" $(KC_APP)/Contents/embedded.provisionprofile
	printf '%s\n' '<?xml version="1.0" encoding="UTF-8"?>' \
		'<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">' \
		'<plist version="1.0"><dict>' \
		'<key>CFBundleIdentifier</key><string>$(KC_ID)</string>' \
		'<key>CFBundleExecutable</key><string>kcchecks</string>' \
		'<key>CFBundleName</key><string>KCChecks</string>' \
		'<key>CFBundlePackageType</key><string>APPL</string>' \
		'<key>CFBundleVersion</key><string>1</string>' \
		'<key>CFBundleShortVersionString</key><string>1</string>' \
		'<key>LSUIElement</key><true/>' \
		'</dict></plist>' > $(KC_APP)/Contents/Info.plist
	printf '%s\n' '<?xml version="1.0" encoding="UTF-8"?>' \
		'<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">' \
		'<plist version="1.0"><dict>' \
		'<key>com.apple.application-identifier</key><string>$(TEAM_ID).$(KC_ID)</string>' \
		'<key>com.apple.developer.team-identifier</key><string>$(TEAM_ID)</string>' \
		'<key>keychain-access-groups</key><array><string>$(TEAM_ID).$(KC_ID)</string></array>' \
		'</dict></plist>' > kcchecks.entitlements
	codesign --force --options runtime --sign "$(SIGN_ID)" --entitlements kcchecks.entitlements $(KC_APP)
	codesign -dv --entitlements - $(KC_APP) 2>&1 | grep -E 'Identifier|Authority=|TeamIdentifier|keychain|application-identifier'
	@echo "run it as: ./$(KC_APP)/Contents/MacOS/kcchecks b-make ... $(TEAM_ID).$(KC_ID)"

kc-bundle-rebuild:
	$(MAKE) kc-bundle KC_DEFINE="-D REBUILT"

# Removes what the kc targets built. Keychain items are not files: README.md,
# section 8, says how they are removed.
kc-clean:
	rm -rf kcchecks kcchecks-other kcchecks-sameteam kcchecks.entitlements $(KC_APP)
