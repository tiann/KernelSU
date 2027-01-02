KDIR := $(KDIR)
MDIR := $(realpath $(dir $(abspath $(lastword $(MAKEFILE_LIST)))))
ODIR := $(MDIR)
KERNEL_RELEASE := $(shell cat $(KDIR)/include/config/kernel.release 2>/dev/null)
KERNEL_HAS_MO := $(shell echo "$(KERNEL_RELEASE)" | \
	awk -F. '{print ($$1 > 6 || ($$1 == 6 && $$2 >= 13))}')

# Linux 6.13 added MO= for a separate module output directory.
ifeq ($(KERNEL_HAS_MO),1)
KBUILD_ARGS := M=$(MDIR) MO=$(ODIR)
else
KBUILD_ARGS := M=$(ODIR) src=$(MDIR)
endif

$(info -- KDIR: $(KDIR))
$(info -- MDIR: $(MDIR))
$(info -- OUTPUT DIR: $(ODIR))
$(info -- KERNEL RELEASE: $(KERNEL_RELEASE))
$(info -- KBUILD_ARGS: $(KBUILD_ARGS))

.PHONY: all 16k compdb clean format check-format

all: check_symbol
	$(MAKE) -C $(KDIR) $(KBUILD_ARGS) modules compile_commands.json -j$(shell nproc)
	./check_symbol $(ODIR)/kernelsu.ko $(KDIR)/vmlinux

# A module only works on kernels with the page size it was built for, and the
# KDIRs shipped with ddk are 4K.
16k: check_symbol
	SRC=$(realpath $(KDIR)/source) KDIR=$(KDIR)-16k $(MDIR)/tools/prepare-ddk-16k.sh
	$(MAKE) -C $(KDIR)-16k $(KBUILD_ARGS) ARCH=arm64 LLVM=1 LLVM_IAS=1 KBUILD_MODPOST_WARN=1 modules -j$(shell nproc)
	./check_symbol $(ODIR)/kernelsu.ko $(KDIR)/vmlinux

compdb:
	python3 $(MDIR)/.vscode/generate_compdb.py -O $(ODIR) $(MDIR)
clean:
	$(MAKE) -C $(KDIR) $(KBUILD_ARGS) clean
	rm check_symbol
check_symbol: tools/check_symbol.c
	$(CC) tools/check_symbol.c -o check_symbol
# preinit/runner/nolibc is vendored verbatim, keep it out of formatting
FORMAT_FILES = find . -path ./preinit/runner/nolibc -prune -o \( -name "*.c" -o -name "*.h" \) -print0

format:
	$(FORMAT_FILES) | xargs -0 clang-format -i
check-format:
	$(FORMAT_FILES) | xargs -0 clang-format --dry-run --Werror

# Keep a new line here!! Because someone may append config
