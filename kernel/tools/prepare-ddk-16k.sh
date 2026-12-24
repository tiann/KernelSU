#!/usr/bin/bash
# Prepare a 16K page arm64 KDIR, the ones shipped with ddk are 4K only.
# Usage: SRC=<kernel source> KDIR=<output> prepare-ddk-16k.sh, ddk's clang must be in PATH

set -e

export ARCH=arm64
export LLVM=1
export LLVM_IAS=1

mkdir -p "$KDIR"
cd "$SRC"

make "O=$KDIR" gki_defconfig
# 47 bit VA / 3 level page tables is what Google's 16K kernels use. It is not the
# default, and page table walks fail if it does not match the running kernel.
scripts/config --file "$KDIR/.config" \
    -d ARM64_4K_PAGES -e ARM64_16K_PAGES -d ARM64_VA_BITS_39 -e ARM64_VA_BITS_47 \
    -d LTO_CLANG -e LTO_NONE -d LTO_CLANG_THIN -d LTO_CLANG_FULL -d THINLTO \
    -d RUST --set-str LOCALVERSION "-16k"
# Selected by RUST. It changes CFI type hashes, so it has to match the kernel.
case "$(make -s --no-print-directory kernelversion)" in
    6.12.*|6.18.*) scripts/config --file "$KDIR/.config" -e CFI_ICALL_NORMALIZE_INTEGERS ;;
esac
make "O=$KDIR" olddefconfig
# Needs a modpost fix and does not matter for the module. olddefconfig enables it.
scripts/config --file "$KDIR/.config" -d EXTENDED_MODVERSIONS
make "O=$KDIR" "-j$(nproc)" modules_prepare
# Ensure UAPI headers are installed so kernel/Kbuild builds the preinit runner.
make "O=$KDIR" "-j$(nproc)" headers
# Let Kbuild generate the SELinux headers in this output tree.
make "O=$KDIR" "-j$(nproc)" security/selinux/built-in.a

test -f "$KDIR/usr/include/linux/unistd.h" || { echo "missing UAPI headers"; exit 1; }
for config in ARM64_16K_PAGES=y ARM64_VA_BITS=47 PGTABLE_LEVELS=3; do
    grep -qx "CONFIG_$config" "$KDIR/.config" || { echo "expected CONFIG_$config"; exit 1; }
done
