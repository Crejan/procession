# pledge's key holder for a Mac (../doc/holder-for-a-mac.md) and its dialog program (../doc/dialog-protocol.md).
#
#   make program TEAM_ID=... CALLER_ID=... PROFILE=... [HOLDER_ID=...]
#                              build/pledge-key-holder.app, the key holder with the provisioning profile PROFILE in it,
#                              and build/pledge-key-holder.entitlements, for a build signed by that team under
#                              HOLDER_ID (CALLER_ID.holder where it is not given), which answers only the program of
#                              that team signed as CALLER_ID; with no team it makes and uses no key
#   make agent HOLDER_ID=...   the property lists of its two launch agents for a check by hand,
#                              build/HOLDER_ID.asking.plist and build/HOLDER_ID.automatic.plist, and
#                              build/get-task-allow.plist
#   make release-agents HOLDER_ID=... INSTALLED_PROGRAM=/absolute/path/to/pledge-key-holder SERVE_ID=... PLEDGE_PROGRAM=/absolute/path/to/pledge
#                              build/release/HOLDER_ID.asking.plist and build/release/HOLDER_ID.automatic.plist, the property
#                              lists of a package's two launch agents of the holder, naming the program where the package puts
#                              it, and build/release/SERVE_ID.plist, the launch agent of `pledge serve` with its Mach service for bound keys; they write no log
#                              file (the holder writes to the unified log as well; what pledge serve says is not kept)
#   make fake                  build/pledge-key-holder-fake, with software keys, for the tests
#   make drive TEAM_ID=... HOLDER_ID=...
#                              build/pledge-key-holder-drive, which speaks to that team's holder by hand
#   make dialog                build/pledge-dialog, the window that shows a request
#   make dialog-scripted       build/pledge-dialog-scripted, without a window, answered by a script, for the tests
#   make dialog-drive          build/pledge-dialog-drive, which speaks to a dialog program by hand
#   make test                  the tests; they start neither program, no window and nothing of the keychain
#   make clean                 removes build/
#
# SWIFTFLAGS is for extras. Everything built, the module cache too, is in build/. Nothing here signs, and nothing
# here loads an agent.

SWIFTC ?= swiftc
SWIFTFLAGS ?=
# The ten characters in parentheses at the end of the signing identity's name.
TEAM_ID ?=
# pledge's code signing identifier: the holder answers no other program. There is no default.
CALLER_ID ?=
# The holder identifier: what the holder is signed under, its CFBundleIdentifier, and the App ID of its profile. Only
# make program has a default, CALLER_ID.holder.
HOLDER_ID ?=
# The full path of the Developer ID provisioning profile for the App ID of the holder identifier. There is no default.
PROFILE ?=
# The absolute path of the holder's program where a package installs it (make release-agents). There is no default.
INSTALLED_PROGRAM ?=
# The label of the launch agent that runs `pledge serve`, and the absolute path of pledge where a package installs it
# (make release-agents). There is no default.
SERVE_ID ?=
PLEDGE_PROGRAM ?=

# The SDK, named to xcrun: swiftc without -sdk asks for the default SDK, which is the one of the selected Command Line Tools and
# which Xcode's tools refuse where Xcode is only given as DEVELOPER_DIR. SDK=path takes another; where xcrun is not there the
# compiler's own default stands.
ifndef SDK
SDK := $(shell xcrun --sdk macosx --show-sdk-path 2>/dev/null)
endif

B = build
# Every warning is an error but a deprecation: a newer SDK deprecates calls without notice, and nothing builds this on
# a Mac before a person does.
FLAGS = -swift-version 5 -warnings-as-errors -Wwarning DeprecatedDeclaration \
	-module-cache-path $(CURDIR)/$(B)/module-cache $(if $(SDK),-sdk $(SDK)) $(SWIFTFLAGS)

# Absolute, so that a test finds its files through #filePath wherever it is started.
SRC = $(CURDIR)/src
CODEC = $(SRC)/Wire.swift $(SRC)/Messages.swift
# Which of real/ and fake/ a program has, its main.swift with it, is fixed when it is built.
SHARED = $(wildcard $(SRC)/*.swift)
REAL = $(wildcard $(SRC)/real/*.swift)
FAKE = $(wildcard $(SRC)/fake/*.swift)
TESTS = $(wildcard $(CURDIR)/tests/*.swift)
DRIVE = $(CURDIR)/tools/drive/main.swift
# What of XPC Swift takes from C.
XPC_HEADER = $(SRC)/real/Xpc.h
XPC = -import-objc-header $(XPC_HEADER)
# The tool: the protocol's bytes, the requirement on the holder and the frame in its message, as the holder has them.
DRIVE_SHARED = $(CODEC) $(SRC)/BuildSignature.swift $(SRC)/PeerRequirement.swift $(SRC)/real/XpcFrame.swift
SERVICE = $(CURDIR)/service

PROGRAM = $(B)/pledge-key-holder
APP = $(B)/pledge-key-holder.app
APP_PROGRAM = $(APP)/Contents/MacOS/pledge-key-holder
ENTITLEMENTS = $(B)/pledge-key-holder.entitlements
PROGRAM_ID = $(or $(HOLDER_ID),$(CALLER_ID).holder)

# The dialog program: window/ or scripted/, never both.
DIALOG_SRC = $(CURDIR)/dialog
DIALOG_SHARED = $(SRC)/Wire.swift $(filter-out $(DIALOG_SRC)/main.swift,$(wildcard $(DIALOG_SRC)/*.swift))
DIALOG_WINDOW = $(wildcard $(DIALOG_SRC)/window/*.swift)
DIALOG_SCRIPTED = $(wildcard $(DIALOG_SRC)/scripted/*.swift)
DIALOG_CODEC = $(SRC)/Wire.swift $(DIALOG_SRC)/DialogMessages.swift
DIALOG_DRIVE = $(CURDIR)/tools/dialog-drive/main.swift
DIALOG_TESTS = $(CURDIR)/tests/Harness.swift $(wildcard $(CURDIR)/tests/dialog/*.swift)

DIALOG = $(B)/pledge-dialog

.PHONY: all program program-values agent release-agents fake drive dialog dialog-scripted dialog-drive test clean FORCE

all: program fake drive dialog dialog-scripted dialog-drive

# Looked at before anything is compiled.
program-values:
	@test -n '$(CALLER_ID)' || { echo 'CALLER_ID is required'; exit 1; }
	@test -f '$(PROFILE)' && test -r '$(PROFILE)' || { echo 'PROFILE is required: the provisioning profile, a readable file'; exit 1; }
	@case '$(PROGRAM_ID)' in *[!A-Za-z0-9.-]*) echo 'HOLDER_ID is letters, digits, dots and hyphens'; exit 1 ;; esac

# The program in its layout, made anew each time, so unsigned. The profile is copied by its bytes alone, without what a
# download attaches to a file.
program: program-values $(PROGRAM)
	@rm -rf $(APP) $(ENTITLEMENTS)
	@mkdir -p $(APP)/Contents/MacOS
	@sed -e 's|@HOLDER_ID@|$(PROGRAM_ID)|g' $(SERVICE)/Info.plist.in > $(APP)/Contents/Info.plist
	@cp $(PROGRAM) $(APP_PROGRAM)
	@cat '$(PROFILE)' > $(APP)/Contents/embedded.provisionprofile
	@chmod 755 $(APP) $(APP)/Contents $(APP)/Contents/MacOS $(APP_PROGRAM)
	@chmod 644 $(APP)/Contents/Info.plist $(APP)/Contents/embedded.provisionprofile
	@sed -e 's|@TEAM@|$(TEAM_ID)|g' -e 's|@GROUP@|$(TEAM_ID).$(PROGRAM_ID)|g' $(SERVICE)/entitlements.in > $(ENTITLEMENTS)
	@chmod 644 $(ENTITLEMENTS)
	@echo 'wrote $(APP) and $(ENTITLEMENTS)'

# launchd takes no property list that its group or others can write.
agent:
	@case '$(HOLDER_ID)' in *[!A-Za-z0-9.-]*) echo 'HOLDER_ID is letters, digits, dots and hyphens'; exit 1 ;; *[A-Za-z]*) ;; *) echo 'HOLDER_ID is required'; exit 1 ;; esac
	@mkdir -p $(B)
	@for role in asking automatic; do \
		sed -e "s|@SERVICE@|$(HOLDER_ID).$$role|g" -e "s|@ROLE@|$$role|g" -e 's|@PROGRAM@|$(CURDIR)/$(APP_PROGRAM)|g' \
			-e 's|@LOG@|$(CURDIR)/$(PROGRAM).log|g' $(SERVICE)/agent.plist.in > $(B)/$(HOLDER_ID).$$role.plist \
		&& chmod 644 $(B)/$(HOLDER_ID).$$role.plist || exit 1; \
	done
	@cp $(SERVICE)/get-task-allow.plist $(B)/get-task-allow.plist
	@chmod 644 $(B)/get-task-allow.plist
	@echo 'wrote $(B)/$(HOLDER_ID).asking.plist, $(B)/$(HOLDER_ID).automatic.plist and $(B)/get-task-allow.plist'

# For the package of a release (ci/package/sign-mac.sh): the same property list, with the program where the package installs
# it. /Library/LaunchAgents is root's, and one file serves every person who logs in, so no log file of one person's.
release-agents:
	@case '$(HOLDER_ID)' in *[!A-Za-z0-9.-]*) echo 'HOLDER_ID is letters, digits, dots and hyphens'; exit 1 ;; *[A-Za-z]*) ;; *) echo 'HOLDER_ID is required'; exit 1 ;; esac
	@case '$(INSTALLED_PROGRAM)' in /*[!A-Za-z0-9._/-]*|*..*) echo 'INSTALLED_PROGRAM is letters, digits, . _ - and / only'; exit 1 ;; /*) ;; *) echo 'INSTALLED_PROGRAM is required: an absolute path'; exit 1 ;; esac
	@case '$(SERVE_ID)' in *[!A-Za-z0-9.-]*) echo 'SERVE_ID is letters, digits, dots and hyphens'; exit 1 ;; *[A-Za-z]*) ;; *) echo 'SERVE_ID is required'; exit 1 ;; esac
	@case '$(PLEDGE_PROGRAM)' in /*[!A-Za-z0-9._/-]*|*..*) echo 'PLEDGE_PROGRAM is letters, digits, . _ - and / only'; exit 1 ;; /*) ;; *) echo 'PLEDGE_PROGRAM is required: an absolute path'; exit 1 ;; esac
	@mkdir -p $(B)/release
	@for role in asking automatic; do \
		sed -e "s|@SERVICE@|$(HOLDER_ID).$$role|g" -e "s|@ROLE@|$$role|g" -e 's|@PROGRAM@|$(INSTALLED_PROGRAM)|g' \
			-e 's|@LOG@|/dev/null|g' $(SERVICE)/agent.plist.in > $(B)/release/$(HOLDER_ID).$$role.plist \
		&& chmod 644 $(B)/release/$(HOLDER_ID).$$role.plist || exit 1; \
	done
	@sed -e 's|@SERVICE@|$(SERVE_ID)|g' -e 's|@PROGRAM@|$(PLEDGE_PROGRAM)|g' $(SERVICE)/serve.plist.in > $(B)/release/$(SERVE_ID).plist \
		&& chmod 644 $(B)/release/$(SERVE_ID).plist || exit 1
	@echo 'wrote $(B)/release/$(HOLDER_ID).asking.plist, $(B)/release/$(HOLDER_ID).automatic.plist and $(B)/release/$(SERVE_ID).plist'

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

$(PROGRAM): $(SHARED) $(REAL) $(XPC_HEADER) $(B)/SigningTeam.swift Makefile
	$(SWIFTC) -O $(FLAGS) $(XPC) $(SHARED) $(REAL) $(B)/SigningTeam.swift -o $@

$(PROGRAM)-no-team: $(SHARED) $(REAL) $(XPC_HEADER) $(B)/NoTeam.swift Makefile
	$(SWIFTC) -O $(FLAGS) $(XPC) $(SHARED) $(REAL) $(B)/NoTeam.swift -o $@

$(PROGRAM)-fake: $(SHARED) $(FAKE) Makefile
	@mkdir -p $(B)
	$(SWIFTC) -O $(FLAGS) $(SHARED) $(FAKE) -o $@

# Written again only when the team or the holder is another one.
$(B)/DriveTarget.swift: FORCE
	@printf '%s\n' '$(TEAM_ID)' | LC_ALL=C grep -qx '[A-Z0-9]\{10\}' || { echo 'TEAM_ID is required: ten capital letters or digits'; exit 1; }
	@case '$(HOLDER_ID)' in *[!A-Za-z0-9.-]*) echo 'HOLDER_ID is letters, digits, dots and hyphens'; exit 1 ;; *[A-Za-z]*) ;; *) echo 'HOLDER_ID is required'; exit 1 ;; esac
	@mkdir -p $(B)
	@printf 'let holderTeam = "%s"\nlet holderIdentifier = "%s"\n' '$(TEAM_ID)' '$(HOLDER_ID)' > $@.new
	@if cmp -s $@.new $@; then rm $@.new; else mv $@.new $@; fi

# For the tests: the tool built for no holder, which shows only that it compiles.
$(B)/NoTarget.swift: Makefile
	@mkdir -p $(B)
	@printf 'let holderTeam = ""\nlet holderIdentifier = ""\n' > $@

$(PROGRAM)-drive: $(DRIVE_SHARED) $(DRIVE) $(XPC_HEADER) $(B)/DriveTarget.swift Makefile
	$(SWIFTC) -O $(FLAGS) $(XPC) $(DRIVE_SHARED) $(B)/DriveTarget.swift $(DRIVE) -o $@

$(PROGRAM)-drive-no-target: $(DRIVE_SHARED) $(DRIVE) $(XPC_HEADER) $(B)/NoTarget.swift Makefile
	$(SWIFTC) -O $(FLAGS) $(XPC) $(DRIVE_SHARED) $(B)/NoTarget.swift $(DRIVE) -o $@

$(B)/holder-tests: $(SHARED) $(filter-out %/main.swift,$(FAKE)) $(TESTS) Makefile
	@mkdir -p $(B)
	$(SWIFTC) -Onone $(FLAGS) $(SHARED) $(filter-out %/main.swift,$(FAKE)) $(TESTS) -o $@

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

test: $(B)/holder-tests $(PROGRAM)-no-team $(PROGRAM)-drive-no-target fake $(B)/dialog-tests dialog dialog-scripted
	$(B)/holder-tests
	sh tests/separate.sh $(PROGRAM)-no-team $(PROGRAM)-fake
	$(B)/dialog-tests
	sh tests/dialog-separate.sh $(DIALOG) $(DIALOG)-scripted

clean:
	rm -rf $(B)
