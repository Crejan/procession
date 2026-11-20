# Builds the throwaway program of the hand checks (README.md).
#
#   make             build sechecks and sechecks-other, print their code signatures
#   make keys        make the five keys of README.md section 4, and copy-keys
#   make clean       remove the binaries and the small files the checks write
#   make clean-keys  remove sechecks-keys and copy-keys (the keys are gone for good)
#
# No target signs anything or raises Touch ID. `make keys` makes keys in the
# Secure Enclave; making a key raised no prompt when the owner ran it (check 0).
# The first compile on a machine takes five to six minutes and prints nothing:
# README.md, section 3.

SWIFTC ?= swiftc
# The flags of README.md, section 3. SWIFTFLAGS is for extras such as
# -module-cache-path <dir> in a session that cannot write the default cache.
SWIFTFLAGS ?=

.PHONY: all keys clean clean-keys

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
