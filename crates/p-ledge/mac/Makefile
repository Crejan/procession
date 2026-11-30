# pledge's key holder for a Mac, speaking doc/holder-protocol.md.
#
#   make test     the tests
#   make clean    removes build/
#
# SWIFTFLAGS is for extras. Everything built, the module cache too, is in build/.

SWIFTC ?= swiftc
SWIFTFLAGS ?=
B = build
FLAGS = -swift-version 5 -warnings-as-errors -module-cache-path $(CURDIR)/$(B)/module-cache $(SWIFTFLAGS)

# Absolute, so that a test finds its files through #filePath wherever it is started.
SHARED = $(wildcard $(CURDIR)/src/*.swift)
TESTS = $(wildcard $(CURDIR)/tests/*.swift)

.PHONY: all test clean

all: test

$(B)/holder-tests: $(SHARED) $(TESTS) Makefile
	@mkdir -p $(B)
	$(SWIFTC) -Onone $(FLAGS) $(SHARED) $(TESTS) -o $@

test: $(B)/holder-tests
	$(B)/holder-tests

clean:
	rm -rf $(B)
