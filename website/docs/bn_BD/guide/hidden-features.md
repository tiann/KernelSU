---
description: KernelSU-এর কম পরিচিত কিছু ফিচার, যেমন /data/adb/ksu/.ksurc থেকে su-এর জন্য কাস্টম shell rc ফাইল লোড করা।
---

# লুকানো ফিচার {#hidden-features}

## .ksurc {#ksurc}

ডিফল্টভাবে `/system/bin/sh` লোড করে `/system/etc/mkshrc`।

`/data/adb/ksu/.ksurc` নামে একটি ফাইল তৈরি করে আপনি su-কে দিয়ে নিজের কাস্টম rc ফাইল লোড করাতে পারেন।
