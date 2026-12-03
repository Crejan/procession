# pledge's key holder for a Mac (../doc/holder-for-a-mac.md) and its dialog program (../doc/dialog-protocol.md).
#
#   make program TEAM_ID=... CALLER_ID=...
#                              build/pledge-key-holder, for a build signed by that team, which answers only the program
#                              of that team signed as CALLER_ID; with no team it makes and uses no key
#   make fake                  build/pledge-key-holder-fake, with software keys, for the tests
#   make drive                 build/pledge-key-holder-drive, which speaks to a holder by hand
#   make dialog                build/pledge-dialog, the window that shows a request
#   make dialog-scripted       build/pledge-dialog-scripted, without a window, answered by a script, for the tests
#   make dialog-drive          build/pledge-dialog-drive, which speaks to a dialog program by hand
#   make spike TEAM_ID=... SPIKE_ID=...
#                              build/xpc-spike-listen and build/xpc-spike-send, two builds more of the sender for the
#                              notarized step, the property lists of both launch agents and get-task-allow.plist: the
#                              spike of the holder over XPC (spike/, run by spike/run.sh)
#   make spike-bundle TEAM_ID=... SPIKE_ID=... PROFILE=...
#                              the spike's two programs, build/xpc-spike.app with the listener and
#                              build/xpc-spike-thief.app with the sender, both with the profile, two entitlements files
#                              and the property list of the bundled listener: the experiment on the data protection
#                              keychain (spike/)
#   make test                  the tests; they start neither program, no window and nothing of the keychain
#   make clean                 removes build/
#
# SWIFTFLAGS is for extras. Everything built, the module cache too, is in build/. Nothing here signs.

SWIFTC ?= swiftc
SWIFTFLAGS ?=
# The ten characters in parentheses at the end of the signing identity's name.
TEAM_ID ?=
# pledge's code signing identifier: the holder answers no other program. There is no default.
CALLER_ID ?=
# An identifier for one run of the spike, in reverse-DNS form: the sender is signed under it, the listener under
# SPIKE_ID.listener. There is no default.
SPIKE_ID ?=
# The full path of the Developer ID provisioning profile for the App ID SPIKE_ID.listener. There is no default.
PROFILE ?=

B = build
# The calls that make an access list have been deprecated since macOS 10.10; every other warning is an error.
FLAGS = -swift-version 5 -warnings-as-errors -Wwarning DeprecatedDeclaration \
	-module-cache-path $(CURDIR)/$(B)/module-cache $(SWIFTFLAGS)

# Absolute, so that a test finds its files through #filePath wherever it is started.
SRC = $(CURDIR)/src
CODEC = $(SRC)/Wire.swift $(SRC)/Messages.swift
SHARED = $(filter-out $(SRC)/main.swift,$(wildcard $(SRC)/*.swift))
REAL = $(wildcard $(SRC)/real/*.swift)
FAKE = $(wildcard $(SRC)/fake/*.swift)
TESTS = $(wildcard $(CURDIR)/tests/*.swift)
DRIVE = $(CURDIR)/tools/drive/main.swift

PROGRAM = $(B)/pledge-key-holder

# The dialog program: window/ or scripted/, never both.
DIALOG_SRC = $(CURDIR)/dialog
DIALOG_SHARED = $(SRC)/Wire.swift $(filter-out $(DIALOG_SRC)/main.swift,$(wildcard $(DIALOG_SRC)/*.swift))
DIALOG_WINDOW = $(wildcard $(DIALOG_SRC)/window/*.swift)
DIALOG_SCRIPTED = $(wildcard $(DIALOG_SRC)/scripted/*.swift)
DIALOG_CODEC = $(SRC)/Wire.swift $(DIALOG_SRC)/DialogMessages.swift
DIALOG_DRIVE = $(CURDIR)/tools/dialog-drive/main.swift
DIALOG_TESTS = $(CURDIR)/tests/Harness.swift $(wildcard $(CURDIR)/tests/dialog/*.swift)

DIALOG = $(B)/pledge-dialog

# The spike. It takes the requirement's text from the holder's sources, so that what it shows holds of that text.
SPIKE = $(CURDIR)/spike
SPIKE_SHARED = $(SRC)/BuildSignature.swift $(SRC)/Caller.swift $(SPIKE)/Shared.swift
SPIKE_BUILD = $(SPIKE_SHARED) $(B)/SpikeBuild.swift
SPIKE_SERVICE = $(SPIKE_ID).listener
SPIKE_PLIST = $(B)/$(SPIKE_SERVICE).plist
SPIKE_NOTARIZED = $(SPIKE_ID).notarized
SPIKE_NOTARIZED_PLIST = $(B)/$(SPIKE_NOTARIZED).plist
SPIKE_BUNDLE_PLIST = $(B)/$(SPIKE_SERVICE).bundle.plist
SPIKE_APP = $(B)/xpc-spike.app
SPIKE_THIEF = $(B)/xpc-spike-thief.app

.PHONY: all program fake drive dialog dialog-scripted dialog-drive spike spike-bundle test clean FORCE

all: program fake drive dialog dialog-scripted dialog-drive

program: $(PROGRAM)
fake: $(PROGRAM)-fake
drive: $(PROGRAM)-drive
dialog: $(DIALOG)
dialog-scripted: $(DIALOG)-scripted
dialog-drive: $(DIALOG)-drive

# Written again only when the team or the caller is another one.
$(B)/SigningTeam.swift: FORCE
	@test -n '$(CALLER_ID)' || { echo 'CALLER_ID is required'; exit 1; }
	@case '$(TEAM_ID)' in *[!A-Z0-9]*) echo 'TEAM_ID is ten capital letters or digits'; exit 1 ;; esac
	@case '$(CALLER_ID)' in *[!A-Za-z0-9.-]*) echo 'CALLER_ID is letters, digits, dots and hyphens'; exit 1 ;; esac
	@mkdir -p $(B)
	@printf 'let signingTeam = "%s"\nlet callerIdentifier = "%s"\n' '$(TEAM_ID)' '$(CALLER_ID)' > $@.new
	@if cmp -s $@.new $@; then rm $@.new; else mv $@.new $@; fi

# For the tests: the real program built for no team and no caller. It makes and uses no key and answers nobody, and
# takes the place of no build for a team.
$(B)/NoTeam.swift: Makefile
	@mkdir -p $(B)
	@printf 'let signingTeam = ""\nlet callerIdentifier = ""\n' > $@

$(PROGRAM): $(SHARED) $(REAL) $(SRC)/main.swift $(B)/SigningTeam.swift Makefile
	$(SWIFTC) -O $(FLAGS) $(SHARED) $(REAL) $(SRC)/main.swift $(B)/SigningTeam.swift -o $@

$(PROGRAM)-no-team: $(SHARED) $(REAL) $(SRC)/main.swift $(B)/NoTeam.swift Makefile
	$(SWIFTC) -O $(FLAGS) $(SHARED) $(REAL) $(SRC)/main.swift $(B)/NoTeam.swift -o $@

$(PROGRAM)-fake: $(SHARED) $(FAKE) $(SRC)/main.swift Makefile
	@mkdir -p $(B)
	$(SWIFTC) -O $(FLAGS) $(SHARED) $(FAKE) $(SRC)/main.swift -o $@

$(PROGRAM)-drive: $(CODEC) $(DRIVE) Makefile
	@mkdir -p $(B)
	$(SWIFTC) -O $(FLAGS) $(CODEC) $(DRIVE) -o $@

$(B)/holder-tests: $(SHARED) $(filter-out %/Parts.swift,$(FAKE)) $(TESTS) Makefile
	@mkdir -p $(B)
	$(SWIFTC) -Onone $(FLAGS) $(SHARED) $(filter-out %/Parts.swift,$(FAKE)) $(TESTS) -o $@

$(DIALOG): $(DIALOG_SHARED) $(DIALOG_WINDOW) $(DIALOG_SRC)/main.swift Makefile
	@mkdir -p $(B)
	$(SWIFTC) -O $(FLAGS) $(DIALOG_SHARED) $(DIALOG_WINDOW) $(DIALOG_SRC)/main.swift -o $@

$(DIALOG)-scripted: $(DIALOG_SHARED) $(DIALOG_SCRIPTED) $(DIALOG_SRC)/main.swift Makefile
	@mkdir -p $(B)
	$(SWIFTC) -O $(FLAGS) $(DIALOG_SHARED) $(DIALOG_SCRIPTED) $(DIALOG_SRC)/main.swift -o $@

$(DIALOG)-drive: $(DIALOG_CODEC) $(DIALOG_DRIVE) Makefile
	@mkdir -p $(B)
	$(SWIFTC) -O $(FLAGS) $(DIALOG_CODEC) $(DIALOG_DRIVE) -o $@

$(B)/dialog-tests: $(DIALOG_CODEC) $(DIALOG_TESTS) Makefile
	@mkdir -p $(B)
	$(SWIFTC) -Onone $(FLAGS) $(DIALOG_CODEC) $(DIALOG_TESTS) -o $@

# Written again only when the team or the identifier is another one.
$(B)/SpikeBuild.swift: FORCE
	@printf '%s\n' '$(TEAM_ID)' | LC_ALL=C grep -qx '[A-Z0-9]\{10\}' || { echo 'TEAM_ID is required: ten capital letters or digits'; exit 1; }
	@case '$(SPIKE_ID)' in *[!A-Za-z0-9.-]*) echo 'SPIKE_ID is letters, digits, dots and hyphens'; exit 1 ;; *[A-Za-z]*) ;; *) echo 'SPIKE_ID is required'; exit 1 ;; esac
	@mkdir -p $(B)
	@printf 'let spikeTeam = "%s"\nlet spikeIdentifier = "%s"\n' '$(TEAM_ID)' '$(SPIKE_ID)' > $@.new
	@if cmp -s $@.new $@; then rm $@.new; else mv $@.new $@; fi

$(B)/xpc-spike-listen: $(SPIKE_BUILD) $(SPIKE)/listen/main.swift $(SPIKE)/Xpc.h Makefile
	$(SWIFTC) -O $(FLAGS) -import-objc-header $(SPIKE)/Xpc.h $(SPIKE_BUILD) $(SPIKE)/listen/main.swift -o $@

$(B)/xpc-spike-send: $(SPIKE_BUILD) $(SPIKE)/send/main.swift $(SPIKE)/Xpc.h Makefile
	$(SWIFTC) -O $(FLAGS) -import-objc-header $(SPIKE)/Xpc.h $(SPIKE_BUILD) $(SPIKE)/send/main.swift -o $@

# The sender again, each with a word of its own in it and so with a cdhash of its own.
$(B)/xpc-spike-send-unnotarized: SPIKE_WORD = SPIKE_UNNOTARIZED
$(B)/xpc-spike-send-offline: SPIKE_WORD = SPIKE_OFFLINE
$(B)/xpc-spike-send-unnotarized $(B)/xpc-spike-send-offline: $(SPIKE_BUILD) $(SPIKE)/send/main.swift $(SPIKE)/Xpc.h Makefile
	$(SWIFTC) -O $(FLAGS) -D $(SPIKE_WORD) -import-objc-header $(SPIKE)/Xpc.h $(SPIKE_BUILD) $(SPIKE)/send/main.swift -o $@

# $(call spike_job,program,file,service[,argument]): the property list of a job of the listener, which starts that
# program with the service and, if there is one, the argument after it.
spike_job = sed -e 's|@SERVICE@|$(3)|g' -e 's|@PROGRAM@|$(CURDIR)/$(1)|g' -e 's|@LOG@|$(CURDIR)/$(B)/spike.log|g' \
	-e '$(if $(4),s|@ARGUMENT@|        <string>$(4)</string>|,/@ARGUMENT@/d)' $(SPIKE)/listener.plist.in > $(2)

# $(call spike_app,bundle,identifier,executable): an app-like bundle around build/executable, with the profile. The
# profile is copied by its bytes alone, without what a download attaches to a file.
define spike_app
@rm -rf $(1)
@mkdir -p $(1)/Contents/MacOS
@sed -e 's|@IDENTIFIER@|$(2)|g' -e 's|@EXECUTABLE@|$(3)|g' $(SPIKE)/Info.plist.in > $(1)/Contents/Info.plist
@cp $(B)/$(3) $(1)/Contents/MacOS/$(3)
@cat '$(PROFILE)' > $(1)/Contents/embedded.provisionprofile
@chmod 755 $(1) $(1)/Contents $(1)/Contents/MacOS $(1)/Contents/MacOS/$(3)
@chmod 644 $(1)/Contents/Info.plist $(1)/Contents/embedded.provisionprofile
endef

# $(call spike_entitlements,template,file)
spike_entitlements = sed -e 's|@TEAM@|$(TEAM_ID)|g' -e 's|@APPID@|$(TEAM_ID).$(SPIKE_SERVICE)|g' $(SPIKE)/$(1) > $(2)

# launchd takes no property list that its group or others can write.
spike: $(B)/xpc-spike-listen $(B)/xpc-spike-send $(B)/xpc-spike-send-unnotarized $(B)/xpc-spike-send-offline
	@$(call spike_job,$(B)/xpc-spike-listen,$(SPIKE_PLIST),$(SPIKE_SERVICE))
	@$(call spike_job,$(B)/xpc-spike-listen,$(SPIKE_NOTARIZED_PLIST),$(SPIKE_NOTARIZED),notarized)
	@cp $(SPIKE)/get-task-allow.plist $(B)/get-task-allow.plist
	@chmod 644 $(SPIKE_PLIST) $(SPIKE_NOTARIZED_PLIST) $(B)/get-task-allow.plist
	@echo 'wrote $(SPIKE_PLIST), $(SPIKE_NOTARIZED_PLIST) and $(B)/get-task-allow.plist'

spike-bundle: $(B)/xpc-spike-listen $(B)/xpc-spike-send
	@test -f '$(PROFILE)' && test -r '$(PROFILE)' || { echo 'PROFILE is required: the provisioning profile, a readable file'; exit 1; }
	$(call spike_app,$(SPIKE_APP),$(SPIKE_SERVICE),xpc-spike-listen)
	$(call spike_app,$(SPIKE_THIEF),$(SPIKE_ID).thief,xpc-spike-send)
	@$(call spike_entitlements,bundle.entitlements.in,$(B)/xpc-spike.entitlements)
	@$(call spike_entitlements,appid.entitlements.in,$(B)/xpc-spike-appid.entitlements)
	@$(call spike_job,$(SPIKE_APP)/Contents/MacOS/xpc-spike-listen,$(SPIKE_BUNDLE_PLIST),$(SPIKE_SERVICE))
	@chmod 644 $(B)/xpc-spike.entitlements $(B)/xpc-spike-appid.entitlements $(SPIKE_BUNDLE_PLIST)
	@echo 'wrote $(SPIKE_APP), $(SPIKE_THIEF), $(B)/xpc-spike.entitlements, $(B)/xpc-spike-appid.entitlements and $(SPIKE_BUNDLE_PLIST)'

test: $(B)/holder-tests $(PROGRAM)-no-team fake $(B)/dialog-tests dialog dialog-scripted
	$(B)/holder-tests
	sh tests/separate.sh $(PROGRAM)-no-team $(PROGRAM)-fake
	$(B)/dialog-tests
	sh tests/dialog-separate.sh $(DIALOG) $(DIALOG)-scripted

clean:
	rm -rf $(B)
