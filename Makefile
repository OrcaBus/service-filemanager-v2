.PHONY: check check-all fix-all install-all test-all

check:
	@pre-commit run --all-files

check-all: check
	@(cd app && $(MAKE) check)

fix-all:
	@(cd app && $(MAKE) fix)

install-all:
	@(cd app && $(MAKE) install)

test-all:
	@(cd app && $(MAKE) test)
