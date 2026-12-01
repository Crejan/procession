# pledge's key holder for a Mac (../doc/holder-for-a-mac.md) and its dialog program (../doc/dialog-protocol.md).
#
#   make program TEAM_ID=...   build/pledge-key-holder, for a build signed by that team; with no team it makes and
#                              uses no key
#   make fake                  build/pledge-key-holder-fake, with software keys, for the tests
#   make drive                 build/pledge-key-holder-drive, which speaks to a holder by hand
#   make dialog                build/pledge-dialog, the window that shows a request
#   make dialog-scripted       build/pledge-dialog-scripted, without a window, answered by a script, for the tests
#   make dialog-drive          build/pledge-dialog-drive, which speaks to a dialog program by hand
#   make test                  the tests; they start neither program, no window and nothing of the keychain
#   make clean                 removes build/
#
# SWIFTFLAGS is for extras. Everything built, the module cache too, is in build/. Nothing here signs.

SWIFTC ?= swiftc
SWIFTFLAGS ?=
# The ten characters in parentheses at the end of the signing identity's name.
TEAM_ID ?=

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

.PHONY: all program fake drive dialog dialog-scripted dialog-drive test clean FORCE

all: program fake drive dialog dialog-scripted dialog-drive

program: $(PROGRAM)
fake: $(PROGRAM)-fake
drive: $(PROGRAM)-drive
dialog: $(DIALOG)
dialog-scripted: $(DIALOG)-scripted
dialog-drive: $(DIALOG)-drive

# Written again only when the team is another one.
$(B)/SigningTeam.swift: FORCE
	@mkdir -p $(B)
	@case '$(TEAM_ID)' in *[!A-Z0-9]*) echo 'TEAM_ID is ten capital letters or digits'; exit 1 ;; esac
	@echo 'let signingTeam = "$(TEAM_ID)"' > $@.new
	@if cmp -s $@.new $@; then rm $@.new; else mv $@.new $@; fi

$(PROGRAM): $(SHARED) $(REAL) $(SRC)/main.swift $(B)/SigningTeam.swift Makefile
	$(SWIFTC) -O $(FLAGS) $(SHARED) $(REAL) $(SRC)/main.swift $(B)/SigningTeam.swift -o $@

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

test: $(B)/holder-tests program fake $(B)/dialog-tests dialog dialog-scripted
	$(B)/holder-tests
	sh tests/separate.sh $(PROGRAM) $(PROGRAM)-fake
	$(B)/dialog-tests
	sh tests/dialog-separate.sh $(DIALOG) $(DIALOG)-scripted

clean:
	rm -rf $(B)
