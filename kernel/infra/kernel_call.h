#ifndef __KSU_KERNEL_CALL_H
#define __KSU_KERNEL_CALL_H

#include <linux/compiler.h>
#include <linux/version.h>

/*
 * Calls to kernel functions whose address comes from kallsyms.
 *
 * With x86 IBT (CONFIG_X86_KERNEL_IBT), an indirect call or jump must land on an ENDBR instruction. At
 * boot the kernel overwrites the ENDBR of every function that it never calls through a pointer (objtool's
 * seal list), and a static function whose address is never taken has no ENDBR at all. Calling such a
 * function through a pointer taken from kallsyms raises #CP, and the kernel BUG()s. That is how the call
 * to kallsyms_on_each_match_symbol killed init while the module was loading.
 *
 * A static call does not branch through a pointer. Once it is updated, its trampoline and, with
 * HAVE_STATIC_CALL_INLINE, each of its call sites become a direct call to the address, which IBT does
 * not check. Kernels without static calls (before 5.10) keep a plain function pointer.
 *
 *   KSU_DEFINE_KERNEL_CALL(name, fn_type);  fn_type is a function type, not a pointer type
 *   ksu_set_kernel_call(name, addr);        addr comes from kallsyms; 0 leaves the call unset
 *   ksu_has_kernel_call(name)
 *   ksu_kernel_call(name)(args...)          only when ksu_has_kernel_call(name)
 *
 * ksu_set_kernel_call may sleep: call it from process context, never under a spinlock.
 */

#if LINUX_VERSION_CODE >= KERNEL_VERSION(5, 10, 0)
#include <linux/static_call.h>

#define KSU_DEFINE_KERNEL_CALL(name, fn_type)                                                                          \
    DEFINE_STATIC_CALL_NULL(ksu_kernel_call_##name, fn_type);                                                          \
    static fn_type *ksu_kernel_call_addr_##name

// The static call is updated before the address is published, so that a caller that sees
// ksu_has_kernel_call() never reaches the empty trampoline.
#define ksu_set_kernel_call(name, addr)                                                                                \
    do {                                                                                                               \
        typeof(ksu_kernel_call_addr_##name) __ksu_addr = (typeof(ksu_kernel_call_addr_##name))(addr);                 \
        if (__ksu_addr)                                                                                                \
            static_call_update(ksu_kernel_call_##name, __ksu_addr);                                                    \
        WRITE_ONCE(ksu_kernel_call_addr_##name, __ksu_addr);                                                           \
    } while (0)

#define ksu_kernel_call(name) static_call(ksu_kernel_call_##name)
#else
#define KSU_DEFINE_KERNEL_CALL(name, fn_type) static fn_type *ksu_kernel_call_addr_##name

#define ksu_set_kernel_call(name, addr)                                                                                \
    (ksu_kernel_call_addr_##name = (typeof(ksu_kernel_call_addr_##name))(addr))

#define ksu_kernel_call(name) ksu_kernel_call_addr_##name
#endif

#define ksu_has_kernel_call(name) (READ_ONCE(ksu_kernel_call_addr_##name) != NULL)

#endif
