---
description: KernelSU মডিউল তৈরির গাইড; এতে আছে মডিউলের layout, module.prop, customize.sh installer, boot script এবং late-load mode।
---

# মডিউল গাইড {#module-guide}

KernelSU একটি মডিউল ব্যবস্থা দেয়, যার মাধ্যমে system পার্টিশনের integrity অক্ষুণ্ন রেখেই system ডিরেক্টরি পরিবর্তন করার ফল পাওয়া যায়। এই ব্যবস্থাটি সাধারণত "systemless" নামে পরিচিত।

KernelSU-এর মডিউল ব্যবস্থা Magisk-এর প্রায় হুবহু একই রকম। আপনি Magisk মডিউল তৈরির সাথে পরিচিত হলে KernelSU মডিউল তৈরিও আপনার কাছে খুবই কাছাকাছি মনে হবে। সে ক্ষেত্রে নিচের মডিউল পরিচিতি বাদ দিয়ে শুধু [Magisk-এর সাথে পার্থক্য](difference-with-magisk.md) পড়লেই চলবে।

::: warning METAMODULE শুধু সিস্টেম ফাইল পরিবর্তনের জন্য দরকার
`system` ডিরেক্টরি মাউন্ট করার জন্য KernelSU একটি [metamodule](metamodule.md) আর্কিটেকচার ব্যবহার করে। **শুধু যদি আপনার মডিউলকে `/system`-এর ফাইল পরিবর্তন করতে হয়** (`system` ডিরেক্টরির মাধ্যমে), তবেই একটি metamodule (যেমন [meta-overlayfs](https://github.com/tiann/KernelSU/releases)) ইনস্টল করা দরকার। মডিউলের অন্যান্য ফিচার, যেমন script, sepolicy rule এবং system.prop, metamodule ছাড়াই কাজ করে।
:::

## WebUI {#webui}

KernelSU-এর মডিউল ইন্টারফেস দেখাতে এবং ব্যবহারকারীর সাথে interact করতে পারে। বিস্তারিত জানতে [WebUI ডকুমেন্টেশন](module-webui.md) দেখুন।

## মডিউল কনফিগারেশন {#module-configuration}

KernelSU-তে একটি built-in কনফিগারেশন ব্যবস্থা আছে, যার মাধ্যমে মডিউল persistent বা temporary key-value সেটিং সংরক্ষণ করতে পারে। বিস্তারিত জানতে [মডিউল কনফিগারেশন ডকুমেন্টেশন](module-config.md) দেখুন।

## One-shot script সমূহ {#one-shot-scripts}

একটি মডিউল ZIP একটি one-shot script-ও হতে পারে, যা KernelSU ম্যানেজার ইনস্টল না করে শুধু একবার চালায়। বিস্তারিত জানতে [One-shot script ডকুমেন্টেশন](module-script.md) দেখুন।

## BusyBox {#busybox}

KernelSU-এর সাথে একটি পূর্ণাঙ্গ ফিচারসমৃদ্ধ BusyBox binary দেওয়া থাকে (SELinux-এর পূর্ণ সাপোর্টসহ)। Executable-টি থাকে `/data/adb/ksu/bin/busybox`-এ। KernelSU-এর BusyBox-এ runtime-এ চালু-বন্ধ করা যায় এমন "ASH Standalone Shell Mode" সাপোর্ট আছে। এই Standalone Mode-এর অর্থ হলো, BusyBox-এর `ash` shell-এ চলার সময় `PATH`-এ যা-ই সেট করা থাকুক না কেন, প্রতিটি কমান্ড সরাসরি BusyBox-এর ভেতরের applet ব্যবহার করবে। যেমন, `ls`, `rm`, `chmod`-এর মতো কমান্ডগুলো `PATH`-এ যা আছে তা ব্যবহার **করবে না** (Android-এ ডিফল্টভাবে সেগুলো যথাক্রমে `/system/bin/ls`, `/system/bin/rm` এবং `/system/bin/chmod`), বরং সরাসরি BusyBox-এর internal applet-কে call করবে। এতে নিশ্চিত হয় যে script সব সময় একটি predictable environment-এ চলবে এবং যে Android ভার্সনেই চলুক না কেন, সব সময় কমান্ডের পূর্ণ সেট হাতে পাবে। কোনো কমান্ডকে জোর করে BusyBox ব্যবহার _না_ করাতে চাইলে executable-টিকে পূর্ণ path দিয়ে call করতে হবে।

KernelSU-এর context-এ চলা প্রতিটি shell script চালানো হয় Standalone Mode চালু থাকা BusyBox-এর `ash` shell-এ। Third-party ডেভেলপারদের জন্য প্রাসঙ্গিক অংশটুকু হলো, সব boot script এবং মডিউল ইনস্টলেশন script এর আওতায় পড়ে।

যারা KernelSU-এর বাইরে এই Standalone Mode ফিচারটি ব্যবহার করতে চান, তাদের জন্য এটি চালু করার 2টি উপায় আছে:

1. Environment variable `ASH_STANDALONE`-এর মান `1` সেট করুন <br>উদাহরণ: `ASH_STANDALONE=1 /data/adb/ksu/bin/busybox sh <script>`
2. Command-line অপশন দিয়ে চালু করুন:<br>`/data/adb/ksu/bin/busybox sh -o standalone <script>`

পরবর্তীতে চালানো সব `sh` shell-ও যাতে Standalone Mode-এ চলে তা নিশ্চিত করতে 1 নম্বর উপায়টিই বেশি ভালো (KernelSU এবং KernelSU ম্যানেজার ভেতরে ভেতরে এটিই ব্যবহার করে), কারণ environment variable child process-গুলোতেও inherit হয়।

::: tip MAGISK-এর সাথে পার্থক্য
KernelSU-এর BusyBox এখন সরাসরি Magisk প্রজেক্ট থেকে compile করা binary ফাইলটিই ব্যবহার করছে। **Magisk-কে ধন্যবাদ!** তাই Magisk ও KernelSU-এর মধ্যে BusyBox script-এর compatibility নিয়ে দুশ্চিন্তার কিছু নেই, কারণ দুটো হুবহু একই!
:::

## KernelSU মডিউল {#kernelsu-modules}

একটি KernelSU মডিউল হলো `/data/adb/modules`-এ রাখা একটি ফোল্ডার, যার structure নিচের মতো:

```txt
/data/adb/modules
├── .
├── .
|
├── $MODID                  <--- ফোল্ডারের নাম হয় মডিউলের ID অনুযায়ী
│   │
│   │      *** মডিউলের পরিচয় ***
│   │
│   ├── module.prop         <--- এই ফাইলে মডিউলের metadata থাকে
│   │
│   │      *** মূল কনটেন্ট ***
│   │
│   ├── system              <--- skip_mount না থাকলে এই ফোল্ডারটি মাউন্ট করা হবে
│   │   ├── ...
│   │   ├── ...
│   │   └── ...
│   │
│   │      *** Status flag ***
│   │
│   ├── skip_mount          <--- এটি থাকলে KernelSU আপনার system ফোল্ডার মাউন্ট করবে না
│   ├── disable             <--- এটি থাকলে মডিউলটি disable থাকবে
│   ├── remove              <--- এটি থাকলে পরের reboot-এ মডিউলটি মুছে ফেলা হবে
│   │
│   │      *** ঐচ্ছিক ফাইল ***
│   │
│   ├── post-fs-data.sh     <--- এই script চালানো হবে post-fs-data-তে
│   ├── post-mount.sh       <--- এই script চালানো হবে post-mount-এ
│   ├── service.sh          <--- এই script চালানো হবে late_start service-এ
│   ├── boot-completed.sh   <--- এই script চালানো হবে boot সম্পূর্ণ হলে
|   ├── uninstall.sh        <--- KernelSU আপনার মডিউল মুছে ফেলার সময় এই script চালানো হবে
|   ├── action.sh           <--- ব্যবহারকারী KernelSU অ্যাপে Action বাটনে ক্লিক করলে এই script চালানো হবে
│   ├── system.prop         <--- এই ফাইলের property-গুলো resetprop দিয়ে system property হিসেবে লোড করা হবে
│   ├── sepolicy.rule       <--- অতিরিক্ত কাস্টম sepolicy rule
│   ├── initrc/             <--- এই ডিরেক্টরির .rc ফাইলগুলো boot-এর সময় init.rc-তে inject করা হবে
│   │   ├── myservice.rc
│   │   └── ...
│   ├── preinit/            <--- preinit.conf ও তার ফাইলগুলো, SELinux policy লোড হওয়ার আগে চালানো হয়
│   │
│   │      *** স্বয়ংক্রিয়ভাবে তৈরি, নিজে হাতে তৈরি বা পরিবর্তন করবেন না ***
│   │
│   ├── vendor              <--- $MODID/system/vendor-এর একটি symlink
│   ├── product             <--- $MODID/system/product-এর একটি symlink
│   ├── system_ext          <--- $MODID/system/system_ext-এর একটি symlink
│   │
│   │      *** অতিরিক্ত যেকোনো ফাইল / ফোল্ডার রাখা যাবে ***
│   │
│   ├── ...
│   └── ...
|
├── another_module
│   ├── .
│   └── .
├── .
├── .
```

::: tip MAGISK-এর সাথে পার্থক্য
KernelSU-তে Zygisk-এর built-in সাপোর্ট নেই, তাই মডিউলে Zygisk সম্পর্কিত কোনো কনটেন্ট নেই। তবে Zygisk মডিউল সাপোর্ট করতে আপনি [ZygiskNext](https://github.com/Dr-TSNG/ZygiskNext) ব্যবহার করতে পারেন। সে ক্ষেত্রে Zygisk মডিউলের কনটেন্ট Magisk যা সাপোর্ট করে তার সাথে হুবহু এক।
:::

### module.prop {#module-prop}

`module.prop` হলো মডিউলের একটি কনফিগারেশন ফাইল। KernelSU-তে কোনো মডিউলে এই ফাইলটি না থাকলে সেটিকে মডিউল হিসেবে গণ্য করা হবে না। ফাইলটির ফরম্যাট নিচের মতো:

```txt
id=<string>
name=<string>
version=<string>
versionCode=<int>
author=<string>
description=<string>
updateJson=<url> (optional)
actionIcon=<path> (optional)
webuiIcon=<path> (optional)
```

- `id`-কে অবশ্যই এই regular expression-এর সাথে মিলতে হবে: `^[a-zA-Z][a-zA-Z0-9._-]+$`<br>
  উদাহরণ: ✓ `a_module`, ✓ `a.module`, ✓ `module-101`, ✗ `a module`, ✗ `1_module`, ✗ `-a-module`<br>
  এটি আপনার মডিউলের **unique identifier**। একবার প্রকাশ করার পর এটি আর বদলানো উচিত নয়।
- `versionCode` অবশ্যই একটি **integer** হতে হবে। এটি ভার্সন তুলনা করতে ব্যবহৃত হয়।
- ওপরে উল্লেখ করা হয়নি এমন বাকিগুলো যেকোনো **এক লাইনের** string হতে পারে।
- অবশ্যই `UNIX (LF)` ধরনের line break ব্যবহার করবেন, `Windows (CR+LF)` বা `Macintosh (CR)` নয়।
- `actionIcon` এবং `webuiIcon` হলো ঐচ্ছিক icon path, যেগুলো ম্যানেজারে মডিউলের action shortcut ও WebUI shortcut-এর ডিফল্ট icon হিসেবে ব্যবহৃত হয়। এই path-গুলো অবশ্যই মডিউলের root ডিরেক্টরির সাপেক্ষে relative হতে হবে। যেমন, `actionIcon=icon/icon.png`-কে `<MODDIR>/icon/icon.png` হিসেবে resolve করা হবে।

::: tip ডাইনামিক DESCRIPTION
মডিউল কনফিগারেশন ব্যবস্থা ব্যবহার করে runtime-এ `description` field-টি dynamically override করা যায়। বিস্তারিত জানতে [মডিউলের description ওভাররাইড করা](module-config.md#overriding-module-description) দেখুন।
:::

### Shell script {#shell-scripts}

`post-fs-data.sh` ও `service.sh`-এর পার্থক্য বুঝতে [Boot script সমূহ](#boot-scripts) অংশটি পড়ুন। অধিকাংশ মডিউল ডেভেলপারের ক্ষেত্রে, শুধু একটি boot script চালানোর দরকার হলে `service.sh`-ই যথেষ্ট; boot সম্পূর্ণ হওয়ার পর script চালাতে চাইলে `boot-completed.sh` ব্যবহার করুন। OverlayFS মাউন্ট হওয়ার পর কিছু করতে চাইলে `post-mount.sh` ব্যবহার করুন।

আপনার মডিউলের সব script-এ মডিউলের base ডিরেক্টরির path পেতে `MODDIR=${0%/*}` ব্যবহার করুন; script-এ মডিউলের path hardcode **করবেন না**।

::: tip MAGISK-এর সাথে পার্থক্য
কোনো script KernelSU-তে চলছে নাকি Magisk-এ, তা বোঝার জন্য `KSU` environment variable ব্যবহার করতে পারেন। KernelSU-তে চললে এর মান `true` সেট করা থাকবে।
:::

### `system` ডিরেক্টরি {#system-directory}

সিস্টেম boot হওয়ার পর এই ডিরেক্টরির কনটেন্ট সিস্টেমের `/system` পার্টিশনের ওপরে overlay করা হবে। এর অর্থ হলো:

::: tip METAMODULE আবশ্যক
`system` ডিরেক্টরি শুধু তখনই মাউন্ট হয় যখন মাউন্ট করার সুবিধা দেয় এমন একটি metamodule (যেমন `meta-overlayfs`) ইনস্টল করা থাকে। মডিউলগুলো কীভাবে মাউন্ট হবে তা metamodule-ই সামলায়। আরও তথ্যের জন্য [Metamodule গাইড](metamodule.md) দেখুন।
:::

1. সিস্টেমের সংশ্লিষ্ট ডিরেক্টরিতে থাকা ফাইলের সাথে একই নামের ফাইলগুলো এই ডিরেক্টরির ফাইল দিয়ে overwrite হয়ে যাবে।
2. সিস্টেমের সংশ্লিষ্ট ডিরেক্টরিতে থাকা ফোল্ডারের সাথে একই নামের ফোল্ডারগুলো এই ডিরেক্টরির ফোল্ডারের সাথে merge হয়ে যাবে।

মূল system ডিরেক্টরির কোনো ফাইল বা ফোল্ডার মুছে ফেলতে চাইলে মডিউল ডিরেক্টরিতে `mknod filename c 0 0` দিয়ে সেই ফাইল/ফোল্ডারের একই নামে একটি ফাইল তৈরি করতে হবে। এতে OverlayFS ব্যবস্থা স্বয়ংক্রিয়ভাবে ফাইলটিকে "whiteout" করে দেবে, যেন সেটি মুছে ফেলা হয়েছে (আসলে /system পার্টিশনে কোনো পরিবর্তন হয় না)।

মুছে ফেলার কাজটি করার জন্য `customize.sh`-এ ডিরেক্টরির একটি তালিকাসহ `REMOVE` নামে একটি variable-ও declare করতে পারেন; KernelSU তখন মডিউলের সংশ্লিষ্ট ডিরেক্টরিগুলোতে স্বয়ংক্রিয়ভাবে `mknod <TARGET> c 0 0` চালাবে। যেমন:

```sh
REMOVE="
/system/app/YouTube
/system/app/Bloatware
"
```

ওপরের তালিকাটির জন্য `mknod $MODPATH/system/app/YouTube c 0 0` এবং `mknod $MODPATH/system/app/Bloatware c 0 0` চালানো হবে; মডিউলটি কার্যকর হওয়ার পর `/system/app/YouTube` ও `/system/app/Bloatware` মুছে যাবে।

সিস্টেমের কোনো ডিরেক্টরি replace করতে চাইলে আপনার মডিউল ডিরেক্টরিতে একই path-এ একটি ডিরেক্টরি তৈরি করতে হবে, এরপর সেই ডিরেক্টরিতে `setfattr -n trusted.overlay.opaque -v y <TARGET>` attribute-টি সেট করতে হবে। এতে OverlayFS ব্যবস্থা স্বয়ংক্রিয়ভাবে সিস্টেমের সংশ্লিষ্ট ডিরেক্টরিটি replace করে দেবে (/system পার্টিশন না বদলেই)।

আপনার `customize.sh` ফাইলে `REPLACE` নামে একটি variable declare করতে পারেন, যাতে replace করতে হবে এমন ডিরেক্টরিগুলোর তালিকা থাকবে; KernelSU তখন আপনার মডিউল ডিরেক্টরিতে প্রয়োজনীয় কাজগুলো স্বয়ংক্রিয়ভাবে করে দেবে। যেমন:

```sh
REPLACE="
/system/app/YouTube
/system/app/Bloatware
"
```

এই তালিকাটি স্বয়ংক্রিয়ভাবে `$MODPATH/system/app/YouTube` ও `$MODPATH/system/app/Bloatware` ডিরেক্টরি তৈরি করবে, এরপর `setfattr -n trusted.overlay.opaque -v y $MODPATH/system/app/YouTube` এবং `setfattr -n trusted.overlay.opaque -v y $MODPATH/system/app/Bloatware` চালাবে। মডিউলটি কার্যকর হওয়ার পর `/system/app/YouTube` ও `/system/app/Bloatware` ফাঁকা ডিরেক্টরি দিয়ে replace হয়ে যাবে।

::: tip MAGISK-এর সাথে পার্থক্য
KernelSU একটি [metamodule আর্কিটেকচার](metamodule.md) ব্যবহার করে, যেখানে মাউন্ট করার দায়িত্ব pluggable metamodule-এর হাতে ছেড়ে দেওয়া হয়। অফিসিয়াল `meta-overlayfs` metamodule systemless পরিবর্তনের জন্য kernel-এর OverlayFS ব্যবহার করে, অন্যদিকে Magisk ব্যবহার করে সরাসরি তার core-এ built-in থাকা magic mount (bind mount)। দুটোরই লক্ষ্য এক: `/system` পার্টিশনকে physically পরিবর্তন না করে `/system`-এর ফাইল পরিবর্তন করা। KernelSU-এর পদ্ধতিটি বেশি flexibility দেয় এবং detection surface কমায়।
:::

OverlayFS নিয়ে আগ্রহ থাকলে Linux Kernel-এর [OverlayFS ডকুমেন্টেশন](https://docs.kernel.org/filesystems/overlayfs.html) পড়ার পরামর্শ দেওয়া হচ্ছে। KernelSU-এর metamodule ব্যবস্থার বিস্তারিত জানতে [Metamodule গাইড](metamodule.md) দেখুন।

### system.prop {#system-prop}

এই ফাইলটি `build.prop`-এর মতো একই ফরম্যাট অনুসরণ করে। প্রতিটি লাইন `[key]=[value]` আকারে থাকে।

### sepolicy.rule {#sepolicy-rule}

আপনার মডিউলের অতিরিক্ত কিছু sepolicy patch দরকার হলে সেই rule-গুলো এই ফাইলে যোগ করুন। এই ফাইলের প্রতিটি লাইন একটি policy statement হিসেবে গণ্য হবে।

### initrc Injection {#initrc-injection}

KernelSU এমন একটি ব্যবস্থা দেয় যার মাধ্যমে সিস্টেমের `init.rc`-তে কাস্টম Android Init RC directive inject করা যায়। এতে মডিউল system পার্টিশন পরিবর্তন না করেই কাস্টম Android service register করতে, property trigger সেট করতে, কিংবা Init language-এর অন্যান্য action সম্পাদন করতে পারে।

Boot-এর সময় KernelSU kernel মডিউল `read()` ও `fstat()` system call intercept করে। Android-এর init process যখন `/system/etc/init/hw/init.rc` পড়ে, KernelSU তখন স্বচ্ছভাবে (transparently) ফাইলটির শেষে কাস্টম RC কনটেন্ট জুড়ে দেয়। init process এই inject করা directive-গুলোকে মূল init.rc কনটেন্টের মতোই parse করে।

Userspace-এর দিকে, ksud সব enable থাকা মডিউলের `.rc` ফাইলগুলো জোড়া লাগিয়ে একটিমাত্র `modules.rc` ফাইল বানায়, যা `/metadata` পার্টিশনে সংরক্ষিত থাকে। কোনো মডিউলের অবস্থা বদলালেই (install, enable, disable, uninstall ইত্যাদি) এই ফাইলটি স্বয়ংক্রিয়ভাবে নতুন করে তৈরি হয়।

#### মডিউলের initrc ফাইল {#module-initrc-files}

আপনার মডিউল ডিরেক্টরিতে একটি `initrc/` subdirectory তৈরি করে সেখানে `.rc` ফাইলগুলো রাখুন:

```txt
/data/adb/modules/<MODID>/
├── initrc/
│   ├── myservice.rc
│   └── another.rc
└── ...
```

::: tip
- ফাইলের extension অবশ্যই `.rc` হতে হবে।
- মডিউলটি enable থাকলেই `initrc/` ডিরেক্টরির সব `.rc` ফাইল অন্তর্ভুক্ত হবে (executable permission লাগে না)।
- ডিরেক্টরির ভেতরে ফাইলগুলো **ফাইলের নামের বর্ণানুক্রমে** প্রসেস করা হয়, আর মডিউলগুলো প্রসেস করা হয় **মডিউল ID-র বর্ণানুক্রমে**।
:::

#### সাধারণ initrc ফাইল {#general-initrc-files}

মডিউল-পর্যায়ের RC ফাইলের পাশাপাশি global ডিরেক্টরিতেও `.rc` ফাইল রাখতে পারেন:

```txt
/data/adb/initrc.d/
├── myservice.rc
└── another.rc
```

::: warning সাধারণ initrc ফাইলের executable permission লাগে
মডিউলের `initrc/` ডিরেক্টরির মতো নয়; `/data/adb/initrc.d/`-এর ফাইলগুলো অন্তর্ভুক্ত হতে হলে সেগুলোর **অবশ্যই executable permission থাকতে হবে**। Executable নয় এমন `.rc` ফাইল কোনো বার্তা ছাড়াই নীরবে বাদ দেওয়া হবে।
:::

সাধারণ `initrc.d/` ফাইলগুলো যেকোনো মডিউলের RC ফাইলের আগে প্রসেস করা হয়।

#### উদাহরণ {#example}

নিচে একটি `.rc` ফাইলের উদাহরণ দেওয়া হলো, যা একটি কাস্টম Android service register করে:

```rc
service myservice /data/adb/modules/mymodule/bin/myservice
    user root
    group root
    disabled
    seclabel u:r:ksu:s0

on property:sys.boot_completed=1
    start myservice
```

এই ফাইলটি `/data/adb/modules/mymodule/initrc/myservice.rc`-এ রাখা হলে boot-এর সময় `myservice` নামে একটি service register হবে এবং `sys.boot_completed=1` হলে সেটি চালু হবে।

#### ম্যানুয়াল refresh {#manual-refresh}

নিচের কমান্ড দিয়ে আপনি নিজে থেকেই `modules.rc` নতুন করে তৈরি করাতে পারেন (পরিবর্তনগুলো পরের boot-এ কার্যকর হবে):

```sh
ksud initrc refresh
```

::: tip
- initrc injection ঘটে boot প্রক্রিয়ার একেবারে শুরুর দিকে (init যখন init.rc পড়ে), post-fs-data এবং যেকোনো মডিউল script চলার **আগে**।
- Inject করা RC কনটেন্টকে init মূল init.rc-এর অংশ হিসেবেই গণ্য করে, তাই Android Init language-এর সব syntax (service definition, trigger, property সেট করা ইত্যাদি) সাপোর্ট করে।
- **late-load mode**-এ initrc injection **পাওয়া যায় না**, কারণ ওই mode-এ system call hook-গুলো ইনস্টল হয় না।
- ksud দিয়ে image প্যাচ করার সময় `--no-custom-rc` parameter দিয়ে মডিউলের RC injection বন্ধ করা যায়।
:::

### preinit {#preinit}

একটি মডিউল **SELinux policy লোড হওয়ার আগে এবং init.rc parse হওয়ার আগে** কয়েকটি action চালাতে পারে, যেমন kernel মডিউল লোড করা, কোনো static program চালানো বা procfs/sysfs-এ লেখা। এগুলো একটি `preinit/` ডিরেক্টরিতে রাখুন, যার বর্ণনা থাকবে `preinit/preinit.conf`-এ:

```txt
/data/adb/modules/<MODID>/
├── preinit/
│   ├── preinit.conf
│   ├── kmod/foo.ko
│   └── bin/fixup
└── ...
```

ksud প্রতিটি enable থাকা মডিউলের পুরো `preinit/` ডিরেক্টরি `/metadata` পার্টিশনে কপি করে। পরের boot-এ, first stage init যখন `/system/bin/init selinux_setup`-এর হাতে নিয়ন্ত্রণ তুলে দেয়, তখন KernelSU kernel মডিউলের ভেতরে embed করা একটি runner action-গুলো চালায়। এই সময়ে `/metadata`, `/system` ও `/vendor` মাউন্ট করা থাকে এবং `/proc`, `/sys` ও `/dev` পাওয়া যায়, কিন্তু তখনো কোনো policy, property service বা ueventd নেই। মডিউলগুলো প্রসেস করা হয় মডিউল ID-র বর্ণানুক্রমে।

#### preinit.conf {#preinit-conf}

প্রতি লাইনে একটি action। `#` দিয়ে শুরু হওয়া লাইন এবং ফাঁকা লাইন উপেক্ষা করা হয়। Argument-গুলো ফাঁকা স্থান (blank) দিয়ে আলাদা করা হয়; কোনো argument-এর ভেতরে ফাঁকা স্থান রাখতে double quote ব্যবহার করুন, আর আক্ষরিক quote বা backslash-এর জন্য `\"` / `\\` ব্যবহার করুন। Variable expand করা **হয় না**। Relative path ধরা হয় মডিউলের preinit ডিরেক্টরির সাপেক্ষে। প্রতিটি লাইন সর্বোচ্চ 4 KB এবং ফাইলটি সর্বোচ্চ 64 KB হতে পারে।

| Action | Syntax | অর্থ |
|---|---|---|
| `insmod` | `insmod <ko> [params...]` | একটি kernel মডিউল লোড করে। Undefined symbol-গুলো kernel-এর kallsyms-এ খুঁজে `init_module`-এর আগে bind করা হয়, তাই মডিউলটি non-exported symbol ব্যবহার করতে পারে; যে মডিউলের এ রকম binding দরকার নেই সেটি `finit_module` দিয়ে লোড করা হয়। Parameter-গুলো space দিয়ে জোড়া লাগানো হয় |
| `exec` | `exec [-t <ms>] <prog> [args...]` | একটি program চালায় এবং সেটি শেষ হওয়ার অপেক্ষা করে। Non-zero exit status মানে ব্যর্থতা। ডিফল্টভাবে 5000 ms পর এটি kill করা হয় |
| `write` | `write <path> <content>` | আগে থেকে থাকা কোনো ফাইলে `content` লেখে, শেষে newline ছাড়া। procfs/sysfs-এর জন্য তৈরি |

কোনো action-এর ব্যর্থতা উপেক্ষা করতে চাইলে তার শেষে `?` যোগ করুন। এ ছাড়া অন্য কোনো action ব্যর্থ হলে **ওই** মডিউলের বাকি অংশ আর চলে না; পরের মডিউলটি তবু চলে।

```txt
# preinit/preinit.conf
insmod   kmod/foo.ko  debug=1 name="a b"
insmod?  kmod/optional.ko
exec -t 10000  bin/fixup --flag
write    /proc/sys/kernel/printk_devkmsg on
```

`exec` দিয়ে চালু করা program-গুলো root হিসেবে, পূর্ণ capabilities নিয়ে এবং SELinux-এর কোনো বিধিনিষেধ ছাড়াই চলে। সেগুলোর working directory হলো মডিউলের preinit ডিরেক্টরি, stdin হলো `/dev/null`, আর stdout/stderr লাইন ধরে ধরে `ksu_preinit[<MODID>]:` prefix সহ kernel log-এ পাঠানো হয়। Environment-এ থাকে শুধু `KSU=true`, `KSU_PREINIT=1`, `MODID`, `PREINIT_DIR` এবং `PATH=/system/bin:/vendor/bin`।

::: warning সীমাবদ্ধতা
- কোনো shell নেই: শুধু **statically linked** program কাজ করে, `/apex` তখনো মাউন্ট হয়নি।
- `/dev`-এ শুধু first stage init-এর তৈরি করা node-গুলোই থাকে; ueventd তখন চলছে না।
- Firmware loader-এর কোনো userspace fallback নেই; firmware সরাসরি `/vendor/firmware` ও এ ধরনের path থেকে লোড করার উপযোগী হতে হবে।
- Property পড়াও যায় না, সেট করাও যায় না।
- শুধু first stage-এর vendor মডিউলগুলোই লোড করা থাকে। যে `.ko` vendor_dlkm-এর (second stage-এ লোড হয়) symbol-এর ওপর নির্ভর করে, সেটি লোড হতে ব্যর্থ হয়।
- কিছুই চলমান রেখে যাওয়া যাবে না: preinit শেষ হওয়ার সময় যেসব process থেকে যায়, সেগুলো সব kill করা হয়। পুরো preinit stage সর্বোচ্চ 30 সেকেন্ডে সীমাবদ্ধ।
- পরিবর্তনগুলো কার্যকর হয় **পরের boot-এ**; hot install-এ preinit চলে না।
- ডিরেক্টরিটি এবং `preinit.conf`-এর (এবং ব্যবহৃত `.ko` / program ফাইলগুলোর) owner অবশ্যই root হতে হবে এবং group বা others-এর write permission থাকা চলবে না। কপি করার সময় ksud নিজেই এটি ঠিক করে দেয়।
- ksud প্রতিটি ফাইলের permission bit ঠিক রাখে (group/other-এর write বাদে)। Installer মডিউলের ফাইলগুলোকে `0644` সেট করে, তাই `exec` দিয়ে চালানো program-এর জন্য `customize.sh`-এ `set_perm $MODPATH/preinit/bin/xxx 0 0 0755` দিতে হবে।
:::

#### /metadata-তে জায়গা {#space-on-metadata}

`/metadata` ছোট (প্রায়ই 10 MB-এর মতো) এবং এতে encryption key ও OTA state-ও থাকে। তাই ksud সেখানে অন্তত 8 MB ফাঁকা রাখে এবং preinit-এর জন্য সর্বোচ্চ 4 MB ব্যবহার করে। মডিউলগুলো মডিউল ID-র বর্ণানুক্রমে কপি করা হয়; যে মডিউলের জায়গা হয় না সেটি পুরোপুরি বাদ দেওয়া হয় এবং installer একটি warning দেখায়। ফলাফল যাচাই করুন এভাবে:

```sh
ksud module preinit status
```

#### Bootloop সুরক্ষা {#bootloop-protection}

কোনো action চালানোর আগে runner একটি boot counter বাড়ায়, যা boot সম্পূর্ণ হলে ksud মুছে দেয়। পরপর 3 বার boot সম্পূর্ণ না হলে preinit বাদ দেওয়া হয় এবং তা disable-ই থাকে, যতক্ষণ না কোনো মডিউলের preinit কনটেন্ট বদলায় অথবা আপনি এটি চালান:

```sh
ksud module preinit reset
```

Charger mode-এও preinit চলে না, আর safe mode সব মডিউল disable করে দেয়, ফলে পরের boot-এর জন্য সেগুলোর preinit কনটেন্ট সরিয়ে ফেলা হয়। নিজে হাতে bootloop থেকে বের হতে চাইলে Recovery থেকে `/metadata/vold/ksu/preinit` (অথবা `/metadata/watchdog/ksu/preinit`, `/metadata/ksu/preinit`, যেটি আছে) মুছে ফেলুন, অথবা stock image-টি `fastboot boot` করে সেখান থেকে মুছে ফেলুন।

::: tip
- **late-load mode**-এ এবং যেসব ডিভাইস two stage init ব্যবহার করে না (Android 10-এর আগে system-as-root নিয়ে বাজারে আসা ডিভাইস) সেগুলোতে preinit **পাওয়া যায় না**।
- চলমান kernel যখন preinit চালায় না (late-load mode, `preinit=0`, অথবা preinit ছাড়া build করা kernel), তখন ksud `/metadata`-তে কিছুই কপি করে না এবং `ksud module preinit status` মডিউলগুলোকে `unsupported` হিসেবে দেখায়।
- KernelSU kernel মডিউলের `preinit=0` parameter দিয়ে preinit পুরোপুরি বন্ধ করা যায়; `ksud boot-patch` / `boot-patch-v2`-এ `--no-preinit` দিলে এই parameter সেট হয়।
- যে-ই `/metadata`-তে লিখতে পারে, সে-ই এত আগের পর্যায়ে code চালাতে পারে। শুধু বিশ্বস্ত মডিউলই ইনস্টল করুন।
:::

## মডিউল installer {#module-installer}

KernelSU মডিউল installer হলো ZIP ফাইলে প্যাকেজ করা একটি KernelSU মডিউল, যা KernelSU ম্যানেজারে ফ্ল্যাশ করা যায়। সবচেয়ে সরল KernelSU মডিউল installer হলো ZIP ফাইল হিসেবে প্যাক করা একটি KernelSU মডিউলই।

```txt
module.zip
│
├── customize.sh                       <--- (ঐচ্ছিক, বিস্তারিত পরে)
│                                           এই script-টি update-binary দ্বারা source করা হবে
├── ...
├── ...  /* মডিউলের বাকি ফাইলগুলো */
│
```

::: warning
KernelSU মডিউল custom Recovery-তে ইনস্টল করার উপযোগী **নয়**!
:::

### কাস্টমাইজেশন {#customization}

মডিউল ইনস্টলেশন প্রক্রিয়া কাস্টমাইজ করার দরকার হলে installer-এ `customize.sh` নামে একটি script তৈরি করতে পারেন (ঐচ্ছিক)। সব ফাইল extract হওয়ার এবং ডিফল্ট permission ও secontext প্রয়োগ হওয়ার পর মডিউল installer script এই script-টিকে **source** করবে (execute নয়)। আপনার মডিউলে ডিভাইসের ABI অনুযায়ী বাড়তি setup দরকার হলে, কিংবা মডিউলের কিছু ফাইলে বিশেষ permission/secontext সেট করতে হলে এটি খুবই কাজে লাগে।

ইনস্টলেশন প্রক্রিয়া পুরোপুরি নিজের নিয়ন্ত্রণে নিয়ে কাস্টমাইজ করতে চাইলে `customize.sh`-এ `SKIPUNZIP=1` declare করুন; এতে ডিফল্ট ইনস্টলেশনের সব ধাপ বাদ যাবে। সে ক্ষেত্রে সবকিছু ইনস্টল করার দায়িত্ব আপনার `customize.sh`-এর নিজের।

`customize.sh` script-টি Standalone Mode চালু থাকা KernelSU-এর BusyBox `ash` shell-এ চলে। নিচের variable ও function-গুলো ব্যবহার করা যায়:

#### Variable {#variables}

- `KSU` (bool): script-টি KernelSU environment-এ চলছে তা বোঝানোর variable; এর মান সব সময় true হবে। KernelSU ও Magisk-কে আলাদা করে চিনতে এটি ব্যবহার করতে পারেন।
- `KSU_VER` (string): বর্তমানে ইনস্টল থাকা KernelSU-এর version string (যেমন `v0.4.0`)।
- `KSU_VER_CODE` (int): userspace-এ বর্তমানে ইনস্টল থাকা KernelSU-এর version code (যেমন `10672`)।
- `KSU_KERNEL_VER_CODE` (int): kernel space-এ বর্তমানে ইনস্টল থাকা KernelSU-এর version code (যেমন `10672`)।
- `BOOTMODE` (bool): KernelSU-তে সব সময় `true`।
- `MODPATH` (path): যে path-এ আপনার মডিউলের ফাইলগুলো ইনস্টল হওয়া উচিত।
- `TMPDIR` (path): সাময়িকভাবে ফাইল রাখার জায়গা।
- `ZIPFILE` (path): আপনার মডিউলের ইনস্টলেশন ZIP।
- `ARCH` (string): ডিভাইসের CPU architecture। মান হবে `arm`, `arm64`, `x86` অথবা `x64`।
- `IS64BIT` (bool): `$ARCH` যদি `arm64` বা `x64` হয় তাহলে `true`।
- `API` (int): ডিভাইসের API level (Android ভার্সন) (যেমন Android 6.0-এর জন্য `23`)।
- `KSU_UAPI_VER` (int): KernelSU userspace-এর (ksud) UAPI ভার্সন (যেমন `2`)। Kernel driver-এ breaking change এলে এই ভার্সন বাড়ানো হয়, এবং মডিউল এটি দিয়ে compatibility যাচাই করতে পারে।
- `KSU_RUNTIME_MODE` (string): KernelSU-এর বর্তমান runtime mode। সম্ভাব্য মান: `built-in` (অর্থাৎ GKI mode, kernel-এর ভেতরে compile করা), `lkm` (boot-এর সময় kernel মডিউল হিসেবে লোড করা), অথবা `late-load` (boot-এর পরে kernel মডিউল হিসেবে লোড করা)।
- `KSU_LATE_LOAD` (int?): KernelSU boot-এর পরে late-load করা হলে এই variable-এর মান `1` সেট হয়; অন্যথায় এটি সেট করা থাকে না।
- `KSU_HAS_HOT_INSTALL` (bool): installer [hot install](#hot-install) সাপোর্ট করলে `true`।

::: warning
KernelSU-তে `MAGISK_VER_CODE` সব সময় `25200` এবং `MAGISK_VER` সব সময় `v25.2`। KernelSU চলছে কি না বোঝার জন্য এই দুটি variable ব্যবহার করবেন না।
:::

#### Function {#functions}

```txt
ui_print <msg>
    console-এ <msg> print করে
    'echo' ব্যবহার এড়িয়ে চলুন, কারণ এটি custom recovery-র console-এ দেখায় না

abort <msg>
    console-এ error message <msg> print করে এবং ইনস্টলেশন বন্ধ করে দেয়
    'exit' ব্যবহার এড়িয়ে চলুন, কারণ এতে শেষের cleanup ধাপগুলো বাদ পড়ে যায়

set_perm <target> <owner> <group> <permission> [context]
    [context] সেট করা না থাকলে ডিফল্ট হলো "u:object_r:system_file:s0"
    এই function-টি নিচের কমান্ডগুলোর সংক্ষিপ্ত রূপ:
       chown owner.group target
       chmod permission target
       chcon context target

set_perm_recursive <directory> <owner> <group> <dirpermission> <filepermission> [context]
    [context] সেট করা না থাকলে ডিফল্ট হলো "u:object_r:system_file:s0"
    <directory>-এর সব ফাইলের জন্য এটি call করবে:
       set_perm file owner group filepermission context
    <directory>-এর সব ডিরেক্টরির জন্য (নিজেকে সহ) এটি call করবে:
       set_perm dir owner group dirpermission context
```

### Hot install {#hot-install}

ডিফল্টভাবে, নতুন ইনস্টল করা বা আপডেট করা মডিউল `/data/adb/modules_update`-এ stage করে রাখা হয় এবং reboot-এর পরেই কেবল কার্যকর হয়। আপনার মডিউল যদি শুধু boot-এর সময় ঘটে এমন কিছুর ওপর নির্ভর না করে, তাহলে `customize.sh` KernelSU-কে সেটি তখনই প্রয়োগ করতে বলতে পারে:

```sh
# customize.sh
export MODULE_HOT_INSTALL_REQUEST=true
# ঐচ্ছিক: নতুন ভার্সন live হওয়ার পর চালানোর জন্য আপনার মডিউলের একটি script
export MODULE_HOT_RUN_SCRIPT=hotinstall.sh
```

Request-টি ইনস্টলের সময় মূল্যায়ন করা হয়, তাই reboot দরকার কি না সে সিদ্ধান্ত মডিউল নিজেই নেয়; যেমন, নতুন ভার্সনে `system`-এর ফাইলগুলো না বদলালে তবেই hot install-এর request করা।

Installer (`customize.sh` এবং metamodule-এর `metainstall.sh` সহ) সফলভাবে শেষ হলে KernelSU:

1. `/data/adb/modules/<id>`-কে নতুন ভার্সন দিয়ে replace করে। পুরোনো ডিরেক্টরিটি এক পাশে সরিয়ে রাখা হয় এবং পরের boot-এ গিয়ে মুছে ফেলা হয়, তাই পুরোনো ভার্সন ব্যবহার করতে থাকা process ও mount-গুলো ততক্ষণ পর্যন্ত কাজ করে যায়।
2. মডিউলের `sepolicy.rule` লোড করে। Rule শুধু যোগই করা হয়, কখনো সরানো হয় না; তাই নতুন ভার্সনে বাদ পড়া rule-গুলো পরের reboot পর্যন্ত সক্রিয় থাকে।
3. `MODULE_HOT_RUN_SCRIPT` চালায়, যা মডিউল ডিরেক্টরির সাপেক্ষে একটি relative path; চালানো হয় boot script-এর মতো একই ভাবে: global mount namespace-এ, script-এর ডিরেক্টরিকে working directory করে। এর output installer-এ দেখানো হয়, stdin হলো `/dev/null` এবং `SIGPIPE` উপেক্ষা করা হয়, তাই installer চলে গেলেও background process-গুলো kill হয় না। Installer এর জন্য সর্বোচ্চ 30 সেকেন্ড অপেক্ষা করে; দীর্ঘ সময় ধরে চলা service-গুলো background-এ চালু করুন। Script-টি না থাকলে এই ধাপ বাদ দেওয়া হয়।
4. কোনো `update` flag রেখে যায় না, ফলে ম্যানেজার reboot করতে বলে না।

`sepolicy.rule` লোড করা ব্যর্থ হলেও, কিংবা script ব্যর্থ হলে বা timeout হলেও মডিউলটি hot install অবস্থাতেই থেকে যায়; installer-এর output দেখে নিন।

যেকোনো ইনস্টলের মতোই, আগের ভার্সনটি disable করা থাকলেও এতে মডিউলটি enable হয়ে যায়।

তাৎক্ষণিকভাবে কার্যকর হয়: মডিউলের ফাইলগুলো নিজে, WebUI, `action.sh` এবং `module.prop`-এর তথ্য।

শুধু পরের boot-এ প্রয়োগ হয়: `system` ও অন্যান্য পার্টিশন ডিরেক্টরির ফাইল (metamodule যেগুলো মাউন্ট করে), `system.prop`, `initrc`, `preinit`, এবং `post-fs-data.sh`, `post-mount.sh`, `service.sh` ও `boot-completed.sh` stage-গুলো। Hot install-এর সময় এগুলো চালানো **হয় না**, তবে যথারীতি প্রতিটি boot-এ চলতে থাকে। এগুলোর ফল এখনই দরকার হলে সেটি `MODULE_HOT_RUN_SCRIPT`-এ করুন, যেমন আপনার service চালু করে বা `resetprop` call করে।

পুরোনো ভার্সনটি আপনার হয়ে বন্ধ করে দেওয়া হয় না, আর আপডেটের সময় `uninstall.sh` চালানো হয় না। আপনার মডিউল কোনো daemon চালালে `MODULE_HOT_RUN_SCRIPT`-এর উচিত নতুনটি চালু করার আগে পুরোনো instance-টি বন্ধ করা।

নিচের ক্ষেত্রগুলোতে KernelSU fallback হিসেবে মডিউলটি পরের reboot-এ প্রয়োগ করে এবং কারণটি print করে:

- ইনস্টল হতে থাকা মডিউলটি একটি metamodule।
- ডিভাইসটি safe mode-এ আছে।
- `MODULE_HOT_RUN_SCRIPT` মডিউলের ভেতরের কোনো ফাইলের relative path নয় (মডিউলের বাইরে নির্দেশ করা symlink গ্রহণ করা হয় না)।
- মডিউল ডিরেক্টরিটি replace করা যাচ্ছে না।

## Boot script সমূহ {#boot-scripts}

KernelSU-তে script-গুলোকে চলার mode অনুযায়ী দুই ভাগে ভাগ করা হয়: post-fs-data mode এবং late_start service mode।

- post-fs-data mode
  - এই stage-টি BLOCKING। Execution শেষ না হওয়া পর্যন্ত, অথবা 10 সেকেন্ড পার না হওয়া পর্যন্ত boot প্রক্রিয়া থেমে থাকে।
  - কোনো মডিউল মাউন্ট হওয়ার আগেই script-গুলো চলে। ফলে মডিউল ডেভেলপার মাউন্ট হওয়ার আগে নিজের মডিউলকে dynamically ঠিকঠাক করে নিতে পারেন।
  - এই stage ঘটে Zygote চালু হওয়ার আগে, যার মানে মোটামুটি Android-এর সবকিছুর আগে।
  - **সতর্কতা:** `setprop` ব্যবহার করলে boot প্রক্রিয়ায় deadlock হবে! এর বদলে `resetprop -n <prop_name> <prop_value>` ব্যবহার করুন।
  - **একান্ত প্রয়োজন হলে তবেই এই mode-এ script চালান**।
- late_start service mode
  - এই stage-টি NON-BLOCKING। আপনার script boot প্রক্রিয়ার বাকি অংশের সাথে সমান্তরালে চলে।
  - **অধিকাংশ script চালানোর জন্য এই stage-টিই সুপারিশ করা হয়**।

KernelSU-তে startup script-গুলোকে সংরক্ষণের স্থান অনুযায়ী দুই ভাগে ভাগ করা হয়: সাধারণ script এবং মডিউল script।

- সাধারণ script
  - `/data/adb/post-fs-data.d`, `/data/adb/service.d`, `/data/adb/post-mount.d` অথবা `/data/adb/boot-completed.d`-তে রাখা হয়।
  - Script-টি executable হিসেবে সেট করা থাকলে তবেই চালানো হয় (`chmod +x script.sh`)।
  - `post-fs-data.d`-এর script-গুলো post-fs-data mode-এ চলে, আর `service.d`-এর script-গুলো চলে late_start service mode-এ।
  - ইনস্টলেশনের সময় মডিউলের সাধারণ script যোগ করা **উচিত নয়**।
- মডিউল script
  - মডিউলের নিজের ফোল্ডারে রাখা হয়।
  - মডিউলটি enable থাকলে তবেই চালানো হয়।
  - `post-fs-data.sh` চলে post-fs-data mode-এ, `service.sh` চলে late_start service mode-এ, `boot-completed.sh` চলে boot সম্পূর্ণ হলে, আর `post-mount.sh` চলে OverlayFS মাউন্ট হলে।

সব boot script চলবে Standalone Mode চালু থাকা KernelSU-এর BusyBox `ash` shell-এ।

### Boot script প্রক্রিয়ার ব্যাখ্যা {#boot-scripts-process-explanation}

নিচে Android-এর প্রাসঙ্গিক boot প্রক্রিয়া দেওয়া হলো (কিছু অংশ বাদ দেওয়া হয়েছে); এতে KernelSU-এর কাজগুলোও আছে (শুরুতে asterisk দেওয়া), যা আপনাকে এই মডিউল script-গুলোর উদ্দেশ্য আরও ভালোভাবে বুঝতে সাহায্য করবে:

```txt
0. Bootloader (স্ক্রিনে কিছু নেই)
প্যাচ করা boot.img লোড
kernel লোড:
    - GKI mode: KernelSU integrate করা GKI kernel
    - LKM mode: stock kernel
...

1. kernel exec init (স্ক্রিনে OEM logo):
    - GKI mode: stock init
    - LKM mode: exec ksuinit, insmod kernelsu.ko, exec stock init
mount /dev, /dev/pts, /proc, /sys, etc.
  *preinit: SELinux policy লোড করার আগে kernel মডিউলগুলোর preinit.conf চালায়
property-init -> ডিফল্ট prop পড়া
init.rc পড়া
  *initrc injection: Kernel hook init.rc-এর শেষে KernelSU core RC ও মডিউলের modules.rc জুড়ে দেয়
...
early-init -> init -> late_init
early-fs
   start vold
fs
  mount /vendor, /system, /persist, etc.
post-fs-data
  *safe mode যাচাই
  *post-fs-data.d/-এর সাধারণ script চালানো
  *sepolicy.rule লোড
  *metamodule-এর post-fs-data.sh চালানো (থাকলে)
  *মডিউল script post-fs-data.sh চালানো
    **(Zygisk)./bin/zygisk-ptrace64 monitor
  *system.prop (pre)load (resetprop -n-এর মতোই)
  *metamodule-এর metamount.sh চালানো (সব মডিউল মাউন্ট করে)
  *post-mount.d/-এর সাধারণ script চালানো
  *metamodule-এর post-mount.sh চালানো (থাকলে)
  *মডিউল script post-mount.sh চালানো
zygote-start
load_all_props_action
  *resetprop চালানো (-n অপশনসহ resetprop-এর prop প্রকৃতপক্ষে সেট করা)
... -> boot
  class_start core
    start-service logd, console, vold, etc.
  class_start main
    start-service adb, netd (iptables), zygote, etc.

2. kernel2user init (স্ক্রিনে ROM animation, bootanim service দিয়ে শুরু)
*service.d/-এর সাধারণ script চালানো
*metamodule-এর service.sh চালানো (থাকলে)
*মডিউল script service.sh চালানো
*-p অপশন ছাড়া resetprop-এর prop সেট করা
  **(Zygisk) hook zygote (start zygiskd)
  **(Zygisk) mount zygisksu/module.prop
system অ্যাপ চালু (autostart)
...
boot সম্পূর্ণ (ACTION_BOOT_COMPLETED event broadcast)
*boot-completed.d/-এর সাধারণ script চালানো
*metamodule-এর boot-completed.sh চালানো (থাকলে)
*মডিউল script boot-completed.sh চালানো

3. ব্যবহারকারী চালাতে পারেন (lock screen)
/data/data decrypt করতে password ইনপুট
*-p অপশনসহ resetprop-এর prop প্রকৃতপক্ষে সেট করা
user অ্যাপ চালু (autostart)
```

Android Init Language নিয়ে আগ্রহ থাকলে এর [ডকুমেন্টেশন](https://android.googlesource.com/platform/system/core/+/master/init/README.md) পড়ার পরামর্শ দেওয়া হচ্ছে।

## Late-load mode {#late-load-mode}

ওপরে বর্ণিত standard boot flow-এর পাশাপাশি KernelSU LKM (Loadable Kernel Module)-এর ক্ষেত্রে একটি **late-load mode** সাপোর্ট করে। এই mode-এ KernelSU kernel মডিউলটি init প্রক্রিয়ার সময় নয়, বরং **সিস্টেম পুরোপুরি boot হওয়ার পরে** লোড করা হয়।

### Late-load কখন ঘটে? {#when-does-late-load-happen}

`ksud late-load` কমান্ড চালালে late-load শুরু হয়। এই কমান্ডটি:

1. বর্তমান KMI ভার্সন শনাক্ত করে এবং embed করা asset থেকে সংশ্লিষ্ট `kernelsu.ko` লোড করে।
2. মডিউল initialization-এর কাজগুলো (SELinux rule, allowlist, feature ইত্যাদি) সম্পন্ন করে, যা সাধারণত boot-এর সময় হতো।

সিস্টেম যেহেতু ইতিমধ্যেই পুরোপুরি চালু, তাই boot-এর সময়কার কিছু ব্যবস্থা তখন পাওয়া যায় না বা সেগুলোর দরকার পড়ে না।

### Standard boot-এর সাথে পার্থক্য {#differences-from-standard-boot}

| আচরণ | Standard boot | Late-load mode |
|----------|:---:|:---:|
| init (PID 1) দ্বারা kernel মডিউল লোড | হ্যাঁ | না (boot-এর পরে লোড হয়) |
| initrc injection (মডিউলের `.rc` ফাইল init.rc-তে) | হ্যাঁ | পাওয়া যায় না |
| preinit (মডিউলের `preinit/preinit.conf`) | হ্যাঁ | পাওয়া যায় না |
| ksud-এর জন্য kprobe hook (execve/read/fstat/input) | হ্যাঁ | বাদ দেওয়া হয় |
| Safe mode শনাক্তকরণ (volume key) | হ্যাঁ | সব সময় বন্ধ |
| Boot log সংগ্রহ (logcat/dmesg) | হ্যাঁ | বাদ দেওয়া হয় |
| Magisk-এর সাথে সহাবস্থান যাচাই | হ্যাঁ | বাদ দেওয়া হয় |
| kernel-কে `post-fs-data` event জানানো | হ্যাঁ | বাদ দেওয়া হয় |
| kernel-কে `boot-completed` event জানানো | হ্যাঁ | init-এর সময় সরাসরি সেট করা হয় |
| `post-fs-data.sh` / `post-fs-data.d/` script | হ্যাঁ | `late-load` stage দিয়ে প্রতিস্থাপিত |
| `system.prop` লোড | হ্যাঁ | হ্যাঁ |
| OverlayFS মাউন্ট (metamodule) | হ্যাঁ | হ্যাঁ |
| `post-mount.sh` / `post-mount.d/` script | হ্যাঁ | হ্যাঁ |
| `service.sh` / `service.d/` script | হ্যাঁ | হ্যাঁ |
| `boot-completed.sh` / `boot-completed.d/` script | হ্যাঁ | হ্যাঁ |
| `KSU_LATE_LOAD` environment variable | সেট করা থাকে না | `1` সেট করা থাকে |
| Kernel info flag `0x4` | সেট করা থাকে না | সেট করা থাকে |

### Script চলার ক্রম {#script-execution-order}

late-load mode-এ script চলার ক্রম হলো:

```txt
ksud late-load:
  1. kernelsu.ko লোড করা (আগে থেকে লোড করা না থাকলে)
  2. binary extract করা, মডিউল আপডেট সামলানো, SELinux rule লোড করা, feature init করা
  3. late-load.d/ ও মডিউলের late-load script চালানো (blocking)
  4. system.prop লোড করা (resetprop -n)
  5. metamodule-এর mount script চালানো (OverlayFS)
  6. post-mount.d/ ও মডিউলের post-mount.sh চালানো (blocking)
  7. service.d/ ও মডিউলের service.sh চালানো (non-blocking)
  8. boot-completed.d/ ও মডিউলের boot-completed.sh চালানো (non-blocking)
```

### Late-load-এর নিজস্ব script {#late-load-specific-scripts}

মডিউল একটি `late-load.sh` script দিতে পারে, যা `post-fs-data.sh`-এর বিকল্প হিসেবে **শুধু** late-load mode-এ চলে। এই script-টি OverlayFS মাউন্ট হওয়ার আগে চলে, standard flow-এর `post-fs-data.sh`-এর মতোই।

এ ছাড়া এই stage-এ চালানোর জন্য `/data/adb/late-load.d/`-তে সাধারণ script রাখা যায়।

### Script-এ late-load mode শনাক্ত করা {#detecting-late-load-mode-in-scripts}

মডিউল `KSU_LATE_LOAD` environment variable যাচাই করে late-load mode শনাক্ত করতে পারে:

```sh
if [ "$KSU_LATE_LOAD" = "1" ]; then
    # late-load mode-এ চলছে
    echo "Late-load mode detected"
fi
```

এতে মডিউল সেই অনুযায়ী নিজের আচরণ ঠিক করে নিতে পারে, যেমন শুধু early boot-এর সময় দরকার হয় এমন কাজগুলো বাদ দেওয়া।
