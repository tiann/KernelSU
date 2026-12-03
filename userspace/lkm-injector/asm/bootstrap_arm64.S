/*
 * Minimal ARM64 bootstrap linked directly into a caller-provided kernel text
 * cave. All ksu_ext_* and ksu_* absolute symbols are supplied by the offline
 * injector. Relative branches/ADRP references remain valid after KASLR. The
 * appended capsule is read through the linear map, not through the kernel image
 * mapping, because it lives beyond the link-time _end.
 *
 * Supports KSULKM1 Capsule v3 chained module loading (a.ko -> b.ko -> ...).
 */

    .section .text.ksu_bootstrap, "ax"
    .balign 16
    .global ksu_bootstrap
    .type ksu_bootstrap, %function
ksu_bootstrap:
    /* BTI c, encoded as HINT on CPUs without BTI. */
    .inst 0xd503245f
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    stp x19, x20, [sp, #-16]!
    stp x21, x22, [sp, #-16]!
    stp x23, x24, [sp, #-16]!
    stp x25, x26, [sp, #-16]!
    stp x27, x28, [sp, #-16]!

    /*
     * Preserve the original kernel_init() call before touching x0..x7:
     * on 5.10/5.15 GKI, async_synchronize_full() may be inlined to
     * async_synchronize_cookie_domain(cookie, domain).
     */
    bl ksu_ext_async_synchronize_full

    /* A stub that ran is the first thing a boot log has to show. */
    adrp x0, ksu_hello_message
    add x0, x0, :lo12:ksu_hello_message
    bl ksu_boot_log

    /*
     * x23: capsule, i.e. the linear map alias of the appended capsule:
     * capsule_phys = __pa_symbol(_text) + capsule_image_offset
     * capsule_virt = (capsule_phys - memstart_addr) | PAGE_OFFSET
     */
    bl ksu_capsule_address
    mov x23, x0

    /* Reject a missing/truncated/wrong v3 capsule before touching modules. */
    ldr x8, [x23, #0]
    ldr x9, =ksu_capsule_magic
    cmp x8, x9
    b.ne .Lfail_capsule_magic
    ldr w8, [x23, #8]
    ldr w9, =ksu_capsule_version
    cmp w8, w9
    b.ne .Lfail_capsule_version
    ldr w8, [x23, #12]
    ldr w9, =ksu_capsule_header_size
    cmp w8, w9
    b.ne .Lfail_capsule_header_size
    ldr x8, [x23, #16]
    ldr x9, =ksu_capsule_size
    cmp x8, x9
    b.ne .Lfail_capsule_size
    ldr x8, [x23, #24]
    ldr x9, =ksu_capsule_header_size
    cmp x8, x9
    b.ne .Lfail_modules_offset
    ldr w8, [x23, #32]
    ldr w9, =ksu_module_count
    cmp w8, w9
    b.ne .Lfail_module_count
    ldr w8, [x23, #36]
    mov w9, #64
    cmp w8, w9
    b.ne .Lfail_module_entry_size
    ldr x8, [x23, #48]
    ldr x9, =ksu_args_capsule_offset
    cmp x8, x9
    b.ne .Lfail_args_offset
    ldr x8, [x23, #56]
    ldr x9, =ksu_args_size
    cmp x8, x9
    b.ne .Lfail_args_size

    adrp x0, ksu_capsule_ok_message
    add x0, x0, :lo12:ksu_capsule_ok_message
    ldr x1, =ksu_module_count
    ldr x2, =ksu_args_size
    bl ksu_boot_log

    /*
     * Runtime self-restoring hook: temporarily redirect load_module()'s
     * strndup_user call at the patched site to ksu_strndup_user_adapter for the
     * duration of the capsule module-loading loop. The site address and the patched BL are
     * both KASLR-invariant (PC-relative), so aarch64_insn_patch_text_nosync()
     * can install/restore the exact instruction bytes. Restored below.
     */
    adrp x0, ksu_ext_load_module_strndup_site
    add x0, x0, :lo12:ksu_ext_load_module_strndup_site
    ldr w1, =ksu_strndup_patched_insn
    bl ksu_ext_text_patch_fn
    cbnz w0, .Lfail_hook_strndup

    /* Allocate oversized load_info storage once on the stack (16B aligned). */
    ldr x27, =ksu_load_info_size
    add x27, x27, #15
    and x27, x27, #-16
    sub sp, sp, x27

    mov x24, xzr                  /* idx = 0 */
    ldr x8, =ksu_capsule_header_size
    add x25, x23, x8              /* entry_ptr = capsule + 128 */
    ldr x26, =ksu_module_count    /* module_count */
    cbz x26, .Lmodule_loop_done

.Lmodule_loop:
    /* Zero the stack load_info buffer at the start of every iteration. */
    mov x8, sp
    mov x9, x27
    cbz x9, .Lzero_load_info_done
.Lzero_load_info:
    stp xzr, xzr, [x8], #16
    subs x9, x9, #16
    b.ne .Lzero_load_info
.Lzero_load_info_done:

    ldr x20, [x25, #8]            /* mod_size */
    ldr x28, [x25, #40]           /* mod_flags */

    /* load_module() owns and vfree()s this temporary copy; never vfree here. */
    mov x0, x20
    bl ksu_ext_vmalloc
    cbz x0, .Lfail_vmalloc
    mov x19, x0                   /* x19: vmalloc-ed module */

    ldr x8, [x25, #0]             /* mod_off */
    add x1, x23, x8
    mov x2, x20
    bl ksu_ext_memcpy

    /* Apply compact { Elf64_Sym file offset, kernel image offset } fixups. */
    ldr x8, [x25, #16]            /* fixup_off */
    add x21, x23, x8
    ldr x22, [x25, #24]           /* fixup_count */
    cbz x22, .Lfixups_done
    adrp x12, ksu_image_base
    add x12, x12, :lo12:ksu_image_base
    mov w11, #0xfff1              /* SHN_ABS */
.Lfixup_loop:
    ldr w8, [x21]
    ldr x9, [x21, #8]
    add x10, x19, x8
    strh w11, [x10, #6]           /* Elf64_Sym.st_shndx */
    add x9, x12, x9
    str x9, [x10, #8]             /* Elf64_Sym.st_value */
    add x21, x21, #16
    subs x22, x22, #1
    b.ne .Lfixup_loop
.Lfixups_done:

    ldr x9, =ksu_load_info_hdr_offset
    str x19, [sp, x9]
    ldr x9, =ksu_load_info_len_offset
    str x20, [sp, x9]
    mov x0, sp
    /* uargs: NUL-terminated string inside the capsule args_pool. */
    ldr x8, [x25, #32]            /* args_off */
    add x1, x23, x8
    mov x2, xzr
    bl ksu_ext_load_module

    sxtw x21, w0                  /* rc */
    adrp x0, ksu_load_ok_message
    add x0, x0, :lo12:ksu_load_ok_message
    adrp x1, ksu_load_failed_message
    add x1, x1, :lo12:ksu_load_failed_message
    cmp x21, xzr
    csel x0, x1, x0, lt
    mov x1, x24                   /* idx */
    mov x2, x21                   /* rc */
    bl ksu_boot_log

    cmp x21, xzr
    b.ge .Lmodule_next
    tst x28, #1                   /* MOD_FLAG_OPTIONAL */
    b.eq .Lmodule_loop_done       /* fail-fast on required module */

.Lmodule_next:
    add x24, x24, #1
    add x25, x25, #64
    cmp x24, x26
    b.lo .Lmodule_loop

.Lmodule_loop_done:
    add sp, sp, x27

    /*
     * Always restore load_module()'s exact original strndup_user instruction,
     * whether the loop completed or broke out early on a required-module error.
     * This path is only reached after the capsule was validated and patched;
     * a capsule-validation failure jumps straight to .Lbootstrap_out.
     */
    adrp x0, ksu_ext_load_module_strndup_site
    add x0, x0, :lo12:ksu_ext_load_module_strndup_site
    ldr w1, =ksu_strndup_orig_insn
    bl ksu_ext_text_patch_fn

.Lbootstrap_out:
    /*
     * Self-restore kernel_init()'s call site before returning (on every path:
     * success, capsule validation failure, or strndup hook failure) so no
     * reference to the bootstrap remains in .text.
     */
    adrp x0, ksu_ext_kernel_init_site
    add x0, x0, :lo12:ksu_ext_kernel_init_site
    ldr w1, =ksu_kernel_init_orig_insn
    bl ksu_ext_text_patch_fn

    ldp x27, x28, [sp], #16
    ldp x25, x26, [sp], #16
    ldp x23, x24, [sp], #16
    ldp x21, x22, [sp], #16
    ldp x19, x20, [sp], #16
    ldp x29, x30, [sp], #16
    ret
    .size ksu_bootstrap, . - ksu_bootstrap

/*
 * Every capsule check lands here with the failing field index in w1, so a boot
 * log says which field the stub disagreed with instead of staying silent.
 */
    .balign 16
.Lfail_capsule_magic:
    mov w1, #1
    b .Lcapsule_failed
.Lfail_capsule_version:
    mov w1, #2
    b .Lcapsule_failed
.Lfail_capsule_header_size:
    mov w1, #3
    b .Lcapsule_failed
.Lfail_capsule_size:
    mov w1, #4
    b .Lcapsule_failed
.Lfail_modules_offset:
    mov w1, #5
    b .Lcapsule_failed
.Lfail_module_count:
    mov w1, #6
    b .Lcapsule_failed
.Lfail_module_entry_size:
    mov w1, #7
    b .Lcapsule_failed
.Lfail_args_offset:
    mov w1, #8
    b .Lcapsule_failed
.Lfail_args_size:
    mov w1, #9
    b .Lcapsule_failed
.Lcapsule_failed:
    adrp x0, ksu_capsule_failed_message
    add x0, x0, :lo12:ksu_capsule_failed_message
    bl ksu_boot_log
    b .Lbootstrap_out

.Lfail_vmalloc:
    adrp x0, ksu_vmalloc_failed_message
    add x0, x0, :lo12:ksu_vmalloc_failed_message
    mov x1, x24
    mov x2, x20
    bl ksu_boot_log
    tst x28, #1                   /* MOD_FLAG_OPTIONAL */
    b.ne .Lmodule_next
    b .Lmodule_loop_done

.Lfail_hook_strndup:
    mov w1, w0
    adrp x0, ksu_strndup_hook_failed_message
    add x0, x0, :lo12:ksu_strndup_hook_failed_message
    bl ksu_boot_log
    b .Lbootstrap_out

/*
 * printk(fmt, ...) through a *direct* branch: the injector resolves
 * `ksu_ext_printk` either to the kernel's printk or to `ksu_no_printk` below,
 * and the branch is PC-relative, so KASLR does not matter.
 */
    .balign 16
    .type ksu_boot_log, %function
ksu_boot_log:
    .inst 0xd503245f              /* BTI c */
    b ksu_ext_printk              /* printk returns to our caller */
    .size ksu_boot_log, . - ksu_boot_log

/* The logger target on a kernel that has no printk. */
    .balign 16
    .type ksu_no_printk, %function
ksu_no_printk:
    .inst 0xd503245f              /* BTI c */
    ret
    .size ksu_no_printk, . - ksu_no_printk

/*
 * The capsule's virtual address, reached through the linear map because it
 * lives beyond the link-time _end, i.e. outside the kernel image mapping.
 * Returns in x0 and clobbers x8 only.
 */
    .balign 16
    .type ksu_capsule_address, %function
ksu_capsule_address:
    .inst 0xd503245f              /* BTI c */
    adrp x0, ksu_image_base
    add x0, x0, :lo12:ksu_image_base
    adrp x8, ksu_ext_kimage_voffset
    add x8, x8, :lo12:ksu_ext_kimage_voffset
    ldr x8, [x8]
    sub x0, x0, x8
    ldr x8, =ksu_capsule_image_offset
    add x0, x0, x8
    adrp x8, ksu_ext_memstart_addr
    add x8, x8, :lo12:ksu_ext_memstart_addr
    ldr x8, [x8]
    sub x0, x0, x8
    ldr x8, =ksu_page_offset
    orr x0, x0, x8
    ret
    .size ksu_capsule_address, . - ksu_capsule_address

/*
 * This replaces the arm64_memblock_init() call that reserves
 * [kernel_start, _end). x0 remains the physical kernel start; extending x1
 * makes the same reservation cover the appended capsule, then the original
 * memblock_reserve() returns directly to arm64_memblock_init().
 */
    .balign 16
    .global ksu_memblock_reserve_wrapper
    .type ksu_memblock_reserve_wrapper, %function
ksu_memblock_reserve_wrapper:
    .inst 0xd503245f              /* BTI c */
    ldr x8, =ksu_reserve_extension
    add x1, x1, x8
    b ksu_ext_memblock_reserve
    .size ksu_memblock_reserve_wrapper, . - ksu_memblock_reserve_wrapper

/*
 * Lock-free read-only range check for capsule args_pool:
 *   base = ksu_capsule_address() + ksu_args_capsule_offset
 *   if ((unsigned long)(uargs - base) < ksu_args_size)
 *       return kstrdup(uargs, ksu_gfp_kernel) ?: ERR_PTR(-ENOMEM);
 *   return strndup_user(uargs, max_len);
 * Preserves x1 (max_len) on the fallback tail call.
 */
    .balign 16
    .global ksu_strndup_user_adapter
    .type ksu_strndup_user_adapter, %function
ksu_strndup_user_adapter:
    .inst 0xd503245f              /* BTI c */
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    stp x19, x20, [sp, #-16]!
    mov x19, x0                   /* uargs */
    mov x20, x1                   /* max_len */
    bl ksu_capsule_address
    ldr x8, =ksu_args_capsule_offset
    add x0, x0, x8                /* base */
    sub x8, x19, x0               /* uargs - base */
    ldr x9, =ksu_args_size
    cmp x8, x9
    b.hs .Lduplicate_is_a_user_pointer
    mov x0, x19
    ldr w1, =ksu_gfp_kernel
    bl ksu_ext_kstrdup
    cbnz x0, .Lduplicate_kernel_args_done
    mov x0, #-12                  /* ERR_PTR(-ENOMEM) */
.Lduplicate_kernel_args_done:
    ldp x19, x20, [sp], #16
    ldp x29, x30, [sp], #16
    ret
.Lduplicate_is_a_user_pointer:
    mov x0, x19
    mov x1, x20
    ldp x19, x20, [sp], #16
    ldp x29, x30, [sp], #16
    b ksu_ext_strndup_user
    .size ksu_strndup_user_adapter, . - ksu_strndup_user_adapter

    .ltorg

    .section .rodata.ksu_bootstrap, "a"
    .balign 8
ksu_hello_message:
    .asciz "\0016KernelSU: bootstrap: Hello, KernelSU!\n"
ksu_capsule_ok_message:
    .asciz "\0016KernelSU: bootstrap: capsule ok, modules=%lu, args=%lu bytes\n"
ksu_capsule_failed_message:
    .asciz "\0013KernelSU: bootstrap: capsule check #%d failed, injection skipped\n"
ksu_vmalloc_failed_message:
    .asciz "\0013KernelSU: bootstrap: vmalloc[%lu](%lu) failed\n"
ksu_load_ok_message:
    .asciz "\0016ksu_bootstrap: load_module[%lu] -> %ld\n"
ksu_load_failed_message:
    .asciz "\0013ksu_bootstrap: load_module[%lu] -> %ld\n"
ksu_strndup_hook_failed_message:
    .asciz "\0013KernelSU: bootstrap: strndup_user hook failed (%d), injection skipped\n"
