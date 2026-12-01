# pledge's key holder for a Mac (../doc/holder-for-a-mac.md).
#
#   make program TEAM_ID=...   build/pledge-key-holder, for a build signed by that team; with no team it makes and
#                              uses no key
#   make fake                  build/pledge-key-holder-fake, with software keys, for the tests
#   make drive                 build/pledge-key-holder-drive, which speaks to a holder by hand
#   make test                  the tests; they start neither the program nor anything of the keychain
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

.PHONY: all program fake drive test clean FORCE

all: program fake drive

program: $(PROGRAM)
fake: $(PROGRAM)-fake
drive: $(PROGRAM)-drive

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

test: $(B)/holder-tests program fake
	$(B)/holder-tests
	sh tests/separate.sh $(PROGRAM) $(PROGRAM)-fake

clean:
	rm -rf $(B)
