// SPDX-License-Identifier: GPL-2.0
/*
 * qi_patch: ARM64 BTI/PAC/kCFI-safe inline trampoline and .rodata slot patcher.
 */
#include <linux/kernel.h>
#include <linux/cpu.h>
#include <linux/uaccess.h>
#include <linux/string.h>

#include "klog.h"
#include "hook/patch_memory.h"
#include "qi_internal.h"

#ifdef CONFIG_KSU_SE_QI_INLINE

#define QI_INSN_PACIASP 0xd503233fu
#define QI_INSN_PACIBSP 0xd503237fu
#define QI_INSN_BTI_C 0xd503245fu
#define QI_INSN_BTI_J 0xd503249fu
#define QI_INSN_BTI_JC 0xd50324dfu
#define QI_INSN_LDR_X17_8 0x58000051u /* ldr x17, #8 */
#define QI_INSN_BR_X17 0xd61f0220u /* br x17 */
#define QI_INSN_RET_X17 0xd65f0220u /* ret x17 (BTYPE=00, BTI-safe mid-fn jump) */

static bool qi_insn_is_bti_or_pac(u32 insn)
{
    return insn == QI_INSN_PACIASP || insn == QI_INSN_PACIBSP || insn == QI_INSN_BTI_C || insn == QI_INSN_BTI_J ||
           insn == QI_INSN_BTI_JC;
}

static bool qi_insn_pc_relative(u32 insn)
{
    u32 op;

    if ((insn & 0x1f000000u) == 0x10000000u)
        return true;
    if ((insn & 0x7c000000u) == 0x14000000u)
        return true;
    if ((insn & 0xff000010u) == 0x54000000u)
        return true;
    if ((insn & 0x7e000000u) == 0x34000000u)
        return true;
    if ((insn & 0x7e000000u) == 0x36000000u)
        return true;
    op = insn & 0x3b000000u;
    if (op == 0x18000000u)
        return true;
    return false;
}

static bool qi_verify_words(unsigned long addr, const u32 *expected, u32 n)
{
    u32 i, v;

    for (i = 0; i < n; i++) {
        if (copy_from_kernel_nofault(&v, (const void *)(addr + i * 4u), sizeof(v)) || v != expected[i])
            return false;
    }
    return true;
}

static int __nocfi qi_patch_words(void **addrs, u32 *insns, int cnt)
{
    int rc;

    if (!g_qi_syms.aarch64_insn_patch_text)
        return -ENOSYS;
    cpus_read_lock();
    rc = g_qi_syms.aarch64_insn_patch_text(addrs, insns, cnt);
    cpus_read_unlock();
    return rc;
}

int qi_inline_hook_install(struct qi_inline_hook *h, unsigned long target, void *replace, const u32 *tramp_slot,
                           const char *tag)
{
    u32 first = 0, n, i, tn;
    u32 orig[QI_PATCH_MAX_INSNS];
    u32 entry[QI_PATCH_MAX_INSNS];
    u32 tramp[QI_TRAMP_WORDS];
    void *addrs[QI_TRAMP_WORDS];
    unsigned long back, rep;
    bool pad_bti;
    int rc;

    if (!h || !target || !replace || !tramp_slot)
        return -EINVAL;
    if (h->active)
        return 0;
    if (!g_qi_syms.aarch64_insn_patch_text)
        return -ENOSYS;

    if (copy_from_kernel_nofault(&first, (const void *)target, sizeof(first)))
        return -EFAULT;

    pad_bti = qi_insn_is_bti_or_pac(first);
    n = pad_bti ? 5u : 4u;

    for (i = 0; i < n; i++) {
        if (copy_from_kernel_nofault(&orig[i], (const void *)(target + i * 4u), sizeof(orig[i])))
            return -EFAULT;
        if (qi_insn_pc_relative(orig[i])) {
            pr_err("se_qi: %s prologue+%u insn=%08x is PC-relative\n", tag, i, orig[i]);
            return -EOPNOTSUPP;
        }
    }

    tn = 0;
    tramp[tn++] = QI_INSN_BTI_JC;
    for (i = 0; i < n; i++)
        tramp[tn++] = orig[i];
    back = target + (unsigned long)n * 4u;
    tramp[tn++] = QI_INSN_LDR_X17_8;
    tramp[tn++] = QI_INSN_RET_X17;
    tramp[tn++] = (u32)(back & 0xffffffffu);
    tramp[tn++] = (u32)(back >> 32);

    for (i = 0; i < tn; i++)
        addrs[i] = (void *)((unsigned long)tramp_slot + i * 4u);
    rc = qi_patch_words(addrs, tramp, (int)tn);
    if (rc || !qi_verify_words((unsigned long)tramp_slot, tramp, tn)) {
        pr_err("se_qi: %s tramp patch failed rc=%d\n", tag, rc);
        return rc ? rc : -EIO;
    }

    rep = (unsigned long)replace;
    i = 0;
    if (pad_bti)
        entry[i++] = QI_INSN_BTI_JC;
    entry[i++] = QI_INSN_LDR_X17_8;
    entry[i++] = QI_INSN_BR_X17;
    entry[i++] = (u32)(rep & 0xffffffffu);
    entry[i++] = (u32)(rep >> 32);

    for (i = 0; i < n; i++)
        addrs[i] = (void *)(target + i * 4u);
    rc = qi_patch_words(addrs, entry, (int)n);
    if (rc || !qi_verify_words(target, entry, n)) {
        (void)qi_patch_words(addrs, orig, (int)n);
        pr_err("se_qi: %s entry patch failed rc=%d\n", tag, rc);
        return rc ? rc : -EIO;
    }

    h->target = target;
    h->n_insns = n;
    memcpy(h->saved, orig, n * sizeof(u32));
    h->active = true;
    pr_debug("se_qi: inline hook installed on %s (%u insns, bti=%d)\n", tag, n, pad_bti);
    return 0;
}

void qi_inline_hook_remove(struct qi_inline_hook *h, const char *tag)
{
    void *addrs[QI_PATCH_MAX_INSNS];
    u32 i;
    int rc;

    if (!h || !h->active)
        return;
    for (i = 0; i < h->n_insns; i++)
        addrs[i] = (void *)(h->target + i * 4u);
    rc = qi_patch_words(addrs, h->saved, (int)h->n_insns);
    if (rc)
        pr_warn("se_qi: %s restore failed rc=%d\n", tag, rc);
    else
        pr_debug("se_qi: inline hook restored on %s\n", tag);
    h->active = false;
}

#endif /* CONFIG_KSU_SE_QI_INLINE */

int qi_patch_ptr_slot(void *slot, void *expected, void *replacement, const char *tag)
{
    void *cur = NULL;
    int rc;

    if (!slot || !replacement)
        return -EINVAL;
    if (copy_from_kernel_nofault(&cur, slot, sizeof(cur)))
        return -EFAULT;
    if (expected && cur != expected) {
        pr_warn("se_qi: %s slot mismatch (cur=%px exp=%px)\n", tag, cur, expected);
        return -EINVAL;
    }
    rc = ksu_patch_text(slot, &replacement, sizeof(replacement), KSU_PATCH_TEXT_FLUSH_DCACHE);
    if (rc) {
        pr_err("se_qi: %s slot patch failed rc=%d\n", tag, rc);
        return rc;
    }
    if (copy_from_kernel_nofault(&cur, slot, sizeof(cur)) || cur != replacement) {
        pr_err("se_qi: %s slot verify failed\n", tag);
        return -EIO;
    }
    pr_debug("se_qi: fops slot patched on %s\n", tag);
    return 0;
}
