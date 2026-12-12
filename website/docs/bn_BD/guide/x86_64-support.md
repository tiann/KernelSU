---
description: যেসব x86_64 kernel-এ syscall table hardening-এর কারণে KernelSU-এর syscall hook ভেঙে যায়, সেখানে KernelSU কীভাবে চালাবেন এবং সাপোর্টেড সমাধানগুলোর মধ্যে কোনটি বেছে নেবেন।
---

# x86_64 সাপোর্ট {#x86-64-support}

KernelSU `x86_64` আর্কিটেকচার পুরোপুরি সাপোর্ট করে। তবে upstream kernel-এর সাম্প্রতিক কিছু নিরাপত্তা-সংক্রান্ত পরিবর্তনের কারণে আধুনিক `x86_64` kernel-এ KernelSU ইন্টিগ্রেট করতে বাড়তি কিছু ব্যবস্থা নিতে হয়, যাতে আমাদের unified syscall dispatcher ঠিকভাবে কাজ করতে পারে।

## এটি ভেঙে গেল কেন? {#why-did-it-break}

নতুন kernel ভার্সনগুলোতে syscall table-কে আরও সুরক্ষিত (harden) করার জন্য একটি [commit](https://git.kernel.org/pub/scm/linux/kernel/git/stable/linux.git/commit/?id=1e3ad78334a69b36e107232e337f9d693dcc9df2) যুক্ত করা হয়েছে। এই পরিবর্তনে system call পাথের ভেতরের indirect branch-গুলোকে একগুচ্ছ direct conditional branch-এ রূপান্তর করা হয়েছে।

KernelSU-এর `syscall_hook` মেকানিজম syscall table-এর এন্ট্রি পরিবর্তন করার ওপর নির্ভর করে, যাতে ইন্টারসেপ্ট করা system call-গুলোকে আমাদের unified dispatcher-এ পাঠানো যায়। নতুন hardening যেহেতু syscall পাথটাই বদলে দেয়, তাই kernel syscall table-এর ওই পরিবর্তনগুলো উপেক্ষা করে। এই সীমাবদ্ধতা ঠিকভাবে সামাল না দিয়ে KernelSU যদি লোড হয়ে syscall table hook করার চেষ্টা করে, তাহলে সে call-গুলো রাউট করতে ব্যর্থ হবে এবং kernel panic এড়াতে নিরাপদে initialization বাতিল করে দেবে।

## কীভাবে ঠিক করবেন? {#how-to-fix-it}

`x86_64`-এ syscall hook-এর এই সমস্যা সামলানোর দুটি সাপোর্টেড উপায় আছে:

1. Kernel বিল্ড অপশন `KSU_X86_PATCH_SYSCALL_DISPATCHER` চালু করা।
2. আগের মতো kernel সোর্স প্যাচ পদ্ধতিই ব্যবহার করে যাওয়া।

এর যেকোনো একটি ব্যবহার করলেই চলবে। দুটি একসাথে প্রয়োগ করবেন না।

### অপশন 1: `KSU_X86_PATCH_SYSCALL_DISPATCHER` চালু করুন {#option-1-enable-ksu-x86-patch-syscall-dispatcher}

KernelSU 3.3.0-তে `x86_64`-এর জন্য একটি অফিসিয়াল মেকানিজম যুক্ত হয়েছে: বিল্ড অপশন `KSU_X86_PATCH_SYSCALL_DISPATCHER`।

এই অপশন চালু থাকলে KernelSU রানটাইমে hardened syscall dispatcher-কে ডায়নামিকভাবে প্যাচ করে, ফলে আগের kernel সোর্স প্যাচ সেট ছাড়াই syscall hook কাজ করতে পারে। আপনি যদি KernelSU 3.3.0 বা তার পরের ভার্সন দিয়ে kernel বিল্ড করেন, তাহলে এটিই সুপারিশকৃত পদ্ধতি।

### অপশন 2: আগের kernel সোর্স প্যাচগুলো প্রয়োগ করুন {#option-2-apply-the-original-kernel-source-patches}

`KSU_X86_PATCH_SYSCALL_DISPATCHER` চালু করতে না চাইলে আগের kernel প্যাচ পদ্ধতিই ব্যবহার করে যেতে পারেন।

এই নতুন kernel-গুলোতে KernelSU চালাতে এমন একটি প্যাচ প্রয়োগ করুন, যা দিয়ে নির্দিষ্ট এই syscall hardening-কে bypass করা যায়।

::: danger নিরাপত্তা সতর্কতা
এই দুই সমাধানের যেকোনোটি ব্যবহার করলে আপনি speculative execution দুর্বলতা থেকে সুরক্ষার জন্য তৈরি একটি mitigation-কে জেনেশুনে bypass বা দুর্বল করছেন।

এতে system call-এর ক্ষেত্রে indirect branch-ভিত্তিক আক্রমণের সুযোগ (attack surface) আবার খুলে যায়। **আপনি যদি production সার্ভার চালান, অথবা এমন সিস্টেম চালান যেখানে কঠোর side-channel নিরাপত্তা অত্যন্ত জরুরি, তাহলে এর কোনোটিই ব্যবহার করবেন না।** এই পদ্ধতিগুলো এমন টেস্টিং পরিবেশের জন্য, যেখানে হার্ডওয়্যারের এই নির্দিষ্ট দুর্বলতার mitigation-এর চেয়ে KernelSU-এর মাধ্যমে root অ্যাক্সেসকে বেশি গুরুত্ব দেওয়া হয়।
:::

নিচ থেকে আপনার kernel ভার্সনের সাথে মেলে এমন প্যাচগুলো বেছে নিয়ে প্রয়োগ করুন। এই প্যাচগুলো `X86_FEATURE_INDIRECT_SAFE` নামে একটি ফিচার তৈরি করে, যা kernel cmdline `syscall_hardening=off` দিয়ে সক্রিয় করা যায়।

```
For kernel 6.6:
https://github.com/android-generic/kernel_common/commit/fe9a9b4c320577c30e1f22d04039e414c6a3cdec
https://github.com/android-generic/kernel_common/commit/df772e99e392f24b395ceaf7b26974e3e4828ee9

For kernel 6.12:
https://github.com/android-generic/kernel-zenith/commit/dd2c602268fdc81f4d3b662f6a15142ac0ec7bcd
https://github.com/android-generic/kernel-zenith/commit/7d99237ae5da61c19447138da3282ae37d43857b

For kernel 6.18:
https://github.com/android-generic/kernel-zenith/commit/40b1c323d1ad29c86e041d665c7f089b9a3ccfb5
https://github.com/android-generic/kernel-zenith/commit/f5813e10b7630e1ccd86fc2c4cf30eef60b64a82
```

## কোন পদ্ধতিটি বেছে নেব? {#which-method-should-i-choose}

- আপনি যদি KernelSU 3.3.0 বা তার পরের ভার্সন ব্যবহার করেন এবং KernelSU-এর বিল্ড কনফিগারেশন বদলাতে পারেন, তাহলে `KSU_X86_PATCH_SYSCALL_DISPATCHER` চালু করুন।
- আপনি যদি kernel-side প্যাচের বর্তমান ওয়ার্কফ্লোই বজায় রাখতে চান, তাহলে ওপরের আগের সোর্স প্যাচগুলোই ব্যবহার করে যান।
