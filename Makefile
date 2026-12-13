.PHONY: check check-all fix fix-all install install-all test test-all

check:
	@pnpm audit
	@pnpm prettier
	@pnpm lint
	@pre-commit run --all-files

check-all: check
	@(cd app && $(MAKE) check)

fix:
	@pnpm prettier-fix
	@pnpm lint-fix

fix-all: fix
	@(cd app && $(MAKE) fix)

install:
	@pnpm install --frozen-lockfile

install-all: install
	@(cd app && $(MAKE) install)

test:
	@pnpm test

test-all: test
	@(cd app && $(MAKE) test)
