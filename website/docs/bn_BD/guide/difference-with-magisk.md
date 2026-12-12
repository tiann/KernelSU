---
description: KernelSU ও Magisk মডিউলের মিল ও পার্থক্য; অভিন্ন মডিউল ফরম্যাট, boot script এবং KernelSU-এর নিজস্ব আচরণ নিয়ে আলোচনা।
---

# Magisk-এর সাথে পার্থক্য {#difference-with-magisk}

KernelSU ও Magisk মডিউলের মধ্যে অনেক মিল থাকলেও, দুটির বাস্তবায়ন পদ্ধতি সম্পূর্ণ আলাদা হওয়ায় কিছু পার্থক্য অনিবার্যভাবেই থেকে যায়। আপনার মডিউল Magisk ও KernelSU দুটোতেই চালাতে চাইলে এই পার্থক্যগুলো বোঝা জরুরি।

## মিল {#similarities}

- মডিউলের ফাইল ফরম্যাট: দুটোই মডিউল সাজাতে ZIP ফরম্যাট ব্যবহার করে, এবং মডিউলের ফরম্যাট কার্যত একই।
- মডিউল ইনস্টলের ডিরেক্টরি: দুটোতেই এটি `/data/adb/modules`।
- Systemless: দুটোই মডিউলের মাধ্যমে systemless উপায়ে `/system` পরিবর্তন করা সাপোর্ট করে।
- post-fs-data.sh: চলার সময় ও অর্থ (semantics) হুবহু এক।
- service.sh: চলার সময় ও অর্থ (semantics) হুবহু এক।
- system.prop: সম্পূর্ণ এক।
- sepolicy.rule: সম্পূর্ণ এক।
- BusyBox: দুই ক্ষেত্রেই script চলে "Standalone Mode" চালু থাকা BusyBox-এ।

## পার্থক্য {#differences}

পার্থক্যগুলো বোঝার আগে জানা দরকার, আপনার মডিউল KernelSU-তে চলছে নাকি Magisk-এ, তা কীভাবে শনাক্ত করবেন। মডিউল script চালানো যায় এমন সব জায়গায় (`customize.sh`, `post-fs-data.sh`, `service.sh`) আপনি `KSU` এনভায়রনমেন্ট ভেরিয়েবল দিয়ে এটি আলাদা করতে পারেন। KernelSU-তে এই এনভায়রনমেন্ট ভেরিয়েবলের মান `true` সেট করা থাকে।

কিছু পার্থক্য নিচে দেওয়া হলো:

- KernelSU মডিউল Recovery মোডে ইনস্টল করা যায় না।
- KernelSU মডিউলে Zygisk-এর বিল্ট-ইন সাপোর্ট নেই, তবে [ZygiskNext](https://github.com/Dr-TSNG/ZygiskNext)-এর মাধ্যমে Zygisk মডিউল ব্যবহার করতে পারেন।
- **মডিউল মাউন্টের আর্কিটেকচার**: KernelSU একটি [metamodule সিস্টেম](metamodule.md) ব্যবহার করে, যেখানে মাউন্টের দায়িত্ব প্লাগেবল metamodule-এর (যেমন `meta-overlayfs`) হাতে ছেড়ে দেওয়া হয়; অন্যদিকে Magisk-এ মাউন্টিং তার core-এর মধ্যেই বিল্ট-ইন। KernelSU-তে মডিউল মাউন্ট চালু করতে একটি metamodule ইনস্টল করতে হয়।
- KernelSU মডিউলে ফাইল প্রতিস্থাপন বা মুছে ফেলার পদ্ধতি Magisk থেকে সম্পূর্ণ আলাদা। KernelSU `.replace` পদ্ধতি সাপোর্ট করে না। এর বদলে, সংশ্লিষ্ট ফাইলটি মুছতে `mknod filename c 0 0` দিয়ে একই নামের একটি ফাইল তৈরি করতে হয়।
- BusyBox-এর ডিরেক্টরি আলাদা। KernelSU-এর বিল্ট-ইন BusyBox থাকে `/data/adb/ksu/bin/busybox`-এ, আর Magisk-এ থাকে `/data/adb/magisk/busybox`-এ। **মনে রাখবেন, এটি KernelSU-এর অভ্যন্তরীণ আচরণ এবং ভবিষ্যতে বদলে যেতে পারে!**
- KernelSU `.replace` ফাইল সাপোর্ট করে না, তবে ফাইল ও ফোল্ডার মুছে ফেলতে বা প্রতিস্থাপন করতে `REMOVE` ও `REPLACE` ভেরিয়েবল সাপোর্ট করে।
- Boot প্রক্রিয়া শেষ হওয়ার পর script চালানোর জন্য KernelSU `boot-completed` ধাপ যোগ করেছে।
- মডিউল মাউন্ট সম্পন্ন হওয়ার পর script চালানোর জন্য KernelSU `post-mount` ধাপ যোগ করেছে।
