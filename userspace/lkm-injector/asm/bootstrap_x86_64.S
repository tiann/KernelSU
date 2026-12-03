/*
 * Minimal x86-64 bootstrap linked directly into a caller-provided kernel text
 * cave. All ksu_ext_* and ksu_* symbols are supplied by the offline injector.
 * Relative branches and RIP-relative references stay valid under KASLR; the
 * capsule is reached through the direct map because the injector places it
 * inside the decompressed image, just past _end.
 *
 * Supports KSULKM1 Capsule v3 chained module loading (a.ko -> b.ko -> ...).
 */

    .section .text.ksu_bootstrap, "ax"
    .balign 16
    .global ksu_bootstrap
    .type ksu_bootstrap, @function
ksu_bootstrap:
    endbr64
    pushq %rbx
    pushq %rbp
    pushq %r12
    pushq %r13
    pushq %r14
    pushq %r15
    subq $24, %rsp                           /* 16B aligned; scratch slots at %rbp */
    movq %rsp, %rbp                          /* 0(%rbp)=mod_flags, 8(%rbp)=load_info_size */

    /* Preserve the original kernel_init() call before clobbering any arg regs. */
    call ksu_ext_async_synchronize_full

    /* A stub that ran is the first thing a boot log has to show. */
    leaq ksu_hello_message(%rip), %rdi
    call ksu_boot_log

    /* %r12: capsule, through the direct map (see ksu_capsule_address). */
    call ksu_capsule_address
    movq %rax, %r12

    /* Reject a missing/truncated/wrong v3 capsule before touching modules. */
    movq ksu_capsule_magic_value(%rip), %rax
    cmpq %rax, 0(%r12)
    jne .Lfail_capsule_magic
    movl $ksu_capsule_version, %eax
    cmpl %eax, 8(%r12)
    jne .Lfail_capsule_version
    movl $ksu_capsule_header_size, %eax
    cmpl %eax, 12(%r12)
    jne .Lfail_capsule_header_size
    movq $ksu_capsule_size, %rax
    cmpq %rax, 16(%r12)
    jne .Lfail_capsule_size
    movl $ksu_capsule_header_size, %eax
    cmpq %rax, 24(%r12)
    jne .Lfail_modules_offset
    movl $ksu_module_count, %eax
    cmpl %eax, 32(%r12)
    jne .Lfail_module_count
    cmpl $64, 36(%r12)
    jne .Lfail_module_entry_size
    movq $ksu_args_capsule_offset, %rax
    cmpq %rax, 48(%r12)
    jne .Lfail_args_offset
    movq $ksu_args_size, %rax
    cmpq %rax, 56(%r12)
    jne .Lfail_args_size

    leaq ksu_capsule_ok_message(%rip), %rdi
    movq $ksu_module_count, %rsi
    movq $ksu_args_size, %rdx
    call ksu_boot_log

    /*
     * Runtime self-restoring hook: temporarily redirect load_module()'s
     * strndup_user call to ksu_strndup_user_adapter for the capsule
     * module-loading loop via text_poke_early(addr, &patched, 5). The site address and the patched
     * CALL rel32 are both KASLR-invariant (PC-relative). Restored below.
     */
    leaq ksu_ext_load_module_strndup_site(%rip), %rdi
    leaq ksu_strndup_patched_insn(%rip), %rsi
    movl $5, %edx
    call ksu_ext_text_patch_fn

    /* Allocate oversized load_info storage once on the stack (16B aligned). */
    movq $ksu_load_info_size, %rax
    addq $15, %rax
    andq $-16, %rax
    movq %rax, 8(%rbp)
    subq %rax, %rsp

    xorl %ebx, %ebx                          /* %rbx = idx (0..module_count-1) */
    movq %r12, %r13
    addq $ksu_capsule_header_size, %r13      /* %r13 = entry_ptr (capsule + 128) */
    movq $ksu_module_count, %rax
    testq %rax, %rax
    jz .Lmodule_loop_done

.Lmodule_loop:
    /* Zero the stack load_info buffer at the start of every iteration. */
    movq %rsp, %rdi
    movq 8(%rbp), %rcx
    shrq $3, %rcx
    xorl %eax, %eax
    rep stosq

    movq 8(%r13), %r14                       /* %r14 = mod_size */
    movq 40(%r13), %rax                      /* mod_flags */
    movq %rax, 0(%rbp)

    /* load_module() owns and vfree()s this temporary copy; never vfree here. */
    movq %r14, %rdi
    call ksu_ext_vmalloc
    testq %rax, %rax
    jz .Lfail_vmalloc
    movq %rax, %r15                          /* %r15 = vmalloc-ed module */

    movq %r15, %rdi
    movq %r12, %rsi
    addq 0(%r13), %rsi                       /* capsule + mod_off */
    movq %r14, %rdx                          /* mod_size */
    call ksu_ext_memcpy

    /* Apply compact { Elf64_Sym file offset, kernel image offset } fixups. */
    movq 16(%r13), %rsi                      /* fixup_off */
    addq %r12, %rsi
    movq 24(%r13), %rcx                      /* fixup_count */
    testq %rcx, %rcx
    jz .Lfixups_done
    leaq ksu_image_base(%rip), %r8
.Lfixup_loop:
    movl 0(%rsi), %eax
    movq 8(%rsi), %rdx
    addq %r15, %rax
    movw $0xfff1, 6(%rax)                    /* SHN_ABS */
    leaq (%r8,%rdx), %rdi
    movq %rdi, 8(%rax)                       /* st_value */
    addq $16, %rsi
    decq %rcx
    jnz .Lfixup_loop
.Lfixups_done:

    movq $ksu_load_info_hdr_offset, %rcx
    movq %r15, (%rsp,%rcx)
    movq $ksu_load_info_len_offset, %rcx
    movq %r14, (%rsp,%rcx)

    movq %rsp, %rdi
    /* uargs: NUL-terminated string inside the capsule args_pool. */
    movq %r12, %rsi
    addq 32(%r13), %rsi                      /* capsule + args_off */
    xorl %edx, %edx
    call ksu_ext_load_module

    movslq %eax, %r14                        /* rc (mod_size no longer needed) */
    leaq ksu_load_ok_message(%rip), %rdi
    leaq ksu_load_failed_message(%rip), %rcx
    testq %r14, %r14
    cmovsq %rcx, %rdi
    movq %rbx, %rsi                          /* idx */
    movq %r14, %rdx                          /* rc */
    call ksu_boot_log

    testq %r14, %r14
    jns .Lmodule_next
    testq $1, 0(%rbp)                        /* MOD_FLAG_OPTIONAL */
    jz .Lmodule_loop_done                    /* fail-fast on required module */

.Lmodule_next:
    incq %rbx
    addq $64, %r13
    movq $ksu_module_count, %rax
    cmpq %rax, %rbx
    jb .Lmodule_loop

.Lmodule_loop_done:
    movq %rbp, %rsp

    /*
     * Always restore load_module()'s exact original strndup_user call, whether
     * the loop completed or broke out early on a required-module error. Only
     * reached after the capsule was validated and patched; validation failures
     * jump straight to .Lbootstrap_out.
     */
    leaq ksu_ext_load_module_strndup_site(%rip), %rdi
    leaq ksu_strndup_orig_insn(%rip), %rsi
    movl $5, %edx
    call ksu_ext_text_patch_fn

.Lbootstrap_out:
    /*
     * Always restore kernel_init()'s own 5-byte call site before returning so
     * no reference into the init-tail bootstrap survives free_initmem().
     */
    leaq ksu_ext_kernel_init_site(%rip), %rdi
    leaq ksu_kernel_init_orig_insn(%rip), %rsi
    movl $5, %edx
    call ksu_ext_text_patch_fn

    addq $24, %rsp
    popq %r15
    popq %r14
    popq %r13
    popq %r12
    popq %rbp
    popq %rbx
    ret
    .size ksu_bootstrap, . - ksu_bootstrap

/*
 * Every capsule check lands here with the failing field index in %esi, so a
 * boot log says which field the stub disagreed with instead of staying silent.
 */
    .balign 16
.Lfail_capsule_magic:
    movl $1, %esi
    jmp .Lcapsule_failed
.Lfail_capsule_version:
    movl $2, %esi
    jmp .Lcapsule_failed
.Lfail_capsule_header_size:
    movl $3, %esi
    jmp .Lcapsule_failed
.Lfail_capsule_size:
    movl $4, %esi
    jmp .Lcapsule_failed
.Lfail_modules_offset:
    movl $5, %esi
    jmp .Lcapsule_failed
.Lfail_module_count:
    movl $6, %esi
    jmp .Lcapsule_failed
.Lfail_module_entry_size:
    movl $7, %esi
    jmp .Lcapsule_failed
.Lfail_args_offset:
    movl $8, %esi
    jmp .Lcapsule_failed
.Lfail_args_size:
    movl $9, %esi
    jmp .Lcapsule_failed
.Lcapsule_failed:
    leaq ksu_capsule_failed_message(%rip), %rdi
    call ksu_boot_log
    jmp .Lbootstrap_out

.Lfail_vmalloc:
    leaq ksu_vmalloc_failed_message(%rip), %rdi
    movq %rbx, %rsi
    movq %r14, %rdx
    call ksu_boot_log
    testq $1, 0(%rbp)
    jnz .Lmodule_next
    jmp .Lmodule_loop_done

/*
 * printk(fmt, ...) through a *direct* branch: the injector resolves
 * `ksu_ext_printk` either to the kernel's printk or to `ksu_no_printk` below,
 * and the branch is PC-relative, so KASLR does not matter.
 */
    .balign 16
    .type ksu_boot_log, @function
ksu_boot_log:
    endbr64
    xorl %eax, %eax                          /* x86-64 varargs ABI: 0 XMM regs */
    jmp ksu_ext_printk                      /* printk returns to our caller */
    .size ksu_boot_log, . - ksu_boot_log

/* The logger target on a kernel that has no printk. */
    .balign 16
    .type ksu_no_printk, @function
ksu_no_printk:
    endbr64
    ret
    .size ksu_no_printk, . - ksu_no_printk

/*
 * This replaces the early_reserve_memory() call that reserves
 * [_text, __end_of_kernel_reserve).
 */
    .balign 16
    .global ksu_memblock_reserve_wrapper
    .type ksu_memblock_reserve_wrapper, @function
ksu_memblock_reserve_wrapper:
    endbr64
    addq $ksu_reserve_extension, %rsi
    jmp ksu_ext_memblock_reserve
    .size ksu_memblock_reserve_wrapper, . - ksu_memblock_reserve_wrapper

/*
 * ksu_strndup_user_adapter is only used during the bootstrap's module-loading
 * loop (load_module is restored to strndup_user right after),
 * so it lives in the single .text.ksu_bootstrap section and does not need to
 * survive free_initmem().
 *
 * Lock-free read-only range check for capsule args_pool:
 *   base = ksu_capsule_address() + ksu_args_capsule_offset
 *   if ((unsigned long)(uargs - base) < ksu_args_size)
 *       return kstrdup(uargs, ksu_gfp_kernel) ?: ERR_PTR(-ENOMEM);
 *   return strndup_user(uargs, max_len);
 * Preserves %rsi (max_len) on the fallback tail call.
 */
    .section .text.ksu_bootstrap, "ax"
    .balign 16
    .global ksu_strndup_user_adapter
    .type ksu_strndup_user_adapter, @function
ksu_strndup_user_adapter:
    endbr64
    pushq %rbx
    pushq %r12
    subq $8, %rsp                            /* 16-byte stack alignment */
    movq %rdi, %rbx                          /* uargs */
    movq %rsi, %r12                          /* max_len */
    call ksu_capsule_address
    addq $ksu_args_capsule_offset, %rax
    movq %rbx, %rcx
    subq %rax, %rcx                          /* uargs - base */
    movq $ksu_args_size, %rdx
    cmpq %rdx, %rcx
    jae .Lduplicate_is_a_user_pointer
    movq %rbx, %rdi
    movl $ksu_gfp_kernel, %esi
    call ksu_ext_kstrdup
    addq $8, %rsp
    popq %r12
    popq %rbx
    testq %rax, %rax
    jnz .Lduplicate_kernel_args_done
    movq $-12, %rax                          /* ERR_PTR(-ENOMEM) */
    ret
.Lduplicate_is_a_user_pointer:
    movq %rbx, %rdi
    movq %r12, %rsi
    addq $8, %rsp
    popq %r12
    popq %rbx
    jmp ksu_ext_strndup_user
.Lduplicate_kernel_args_done:
    ret
    .size ksu_strndup_user_adapter, . - ksu_strndup_user_adapter

/*
 * The capsule's address, reached through the direct map.
 * Returns in %rax; clobbers only %rax.
 */
    .balign 16
    .type ksu_capsule_address, @function
ksu_capsule_address:
    endbr64
    leaq ksu_image_base(%rip), %rax          /* runtime _text */
    andl $0x7fffffff, %eax                   /* _text - __START_KERNEL_map */
    addq ksu_phys_base(%rip), %rax           /* __pa_symbol(_text) */
    addq $ksu_capsule_image_offset, %rax     /* capsule physical address */
    addq ksu_page_offset_base(%rip), %rax    /* capsule direct-map address */
    ret
    .size ksu_capsule_address, . - ksu_capsule_address

    .section .rodata.ksu_bootstrap, "a"
    .balign 8
ksu_capsule_magic_value:
    .quad ksu_capsule_magic
    /*
     * Runtime self-restoring hook instruction buffers: [0xe8, rel32] packed
     * into the low 5 bytes of an 8-byte slot. text_poke_early() copies len=5 bytes from
     * these; the rel32 comes from a symbol-defined constant (KASLR-invariant).
     */
    .balign 8
ksu_kernel_init_orig_insn:
    .quad ksu_kernel_init_orig_insn_word
    .balign 8
ksu_strndup_orig_insn:
    .quad ksu_strndup_orig_insn_word
    .balign 8
ksu_strndup_patched_insn:
    .quad ksu_strndup_patched_insn_word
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
