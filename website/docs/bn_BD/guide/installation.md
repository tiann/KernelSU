---
description: Android GKI ডিভাইসে KernelSU কীভাবে ইনস্টল করবেন। ডিভাইস সাপোর্টেড কি না যাচাই করুন, stock boot image-এর ব্যাকআপ নিন, এবং LKM mode বা GKI mode-এ ইনস্টল করুন।
---

# ইনস্টলেশন {#installation}

## আপনার ডিভাইস সাপোর্টেড কি না যাচাই করুন {#check-if-your-device-is-supported}

[GitHub Releases](https://github.com/tiann/KernelSU/releases) থেকে KernelSU ম্যানেজার ডাউনলোড করে আপনার ডিভাইসে ইনস্টল করুন:

- অ্যাপে `Unsupported` দেখালে তার মানে হলো **kernel আপনাকে নিজেই compile করতে হবে**; ফ্ল্যাশ করার জন্য KernelSU আপনাকে কোনো boot.img ফাইল দেবে না, কখনো দেবেও না।
- অ্যাপে `Not installed` দেখালে আপনার ডিভাইস KernelSU-তে অফিসিয়ালি সাপোর্টেড।

::: info
যেসব ডিভাইসে `Unsupported` দেখায়, সেগুলোর জন্য [আনঅফিসিয়ালি সাপোর্টেড ডিভাইস](unofficially-support-devices.md)-এর তালিকাটি দেখতে পারেন। Kernel আপনি নিজেই compile করে নিতে পারেন।
:::

## Stock boot.img-এর ব্যাকআপ নিন {#backup-stock-boot-img}

ফ্ল্যাশ করার আগে stock boot.img-এর ব্যাকআপ নেওয়া অত্যন্ত জরুরি। কোনো bootloop-এ পড়লে fastboot দিয়ে stock factory boot আবার ফ্ল্যাশ করে যেকোনো সময় সিস্টেম আগের অবস্থায় ফিরিয়ে আনতে পারবেন।

::: warning
ফ্ল্যাশ করলে ডেটা হারিয়ে যেতে পারে। পরের ধাপে যাওয়ার আগে এই ধাপটি অবশ্যই ভালোভাবে সেরে নিন! প্রয়োজন মনে করলে ডিভাইসের সব ডেটার ব্যাকআপও নিয়ে রাখতে পারেন।
:::

## প্রয়োজনীয় ধারণা {#necessary-knowledge}

### ADB এবং fastboot {#adb-and-fastboot}

এই টিউটোরিয়ালে ডিফল্টভাবে ADB ও fastboot টুল ব্যবহার করা হবে। এগুলো সম্পর্কে জানা না থাকলে আগে কোনো সার্চ ইঞ্জিনে খুঁজে শিখে নেওয়ার পরামর্শ দিচ্ছি।

### KMI {#kmi}

Kernel Module Interface (KMI): একই KMI-এর kernel ভার্সনগুলো পরস্পরের সাথে **compatible**; GKI-এর "general" বলতে এটাই বোঝায়। উল্টোভাবে, KMI আলাদা হলে সেই kernel-গুলো একে অপরের সাথে compatible নয়, আর আপনার ডিভাইসের KMI থেকে ভিন্ন KMI-এর kernel image ফ্ল্যাশ করলে bootloop হতে পারে।

নির্দিষ্ট করে বললে, GKI ডিভাইসে kernel ভার্সনের ফরম্যাট এ রকম হওয়ার কথা:

```txt
KernelRelease :=
Version.PatchLevel.SubLevel-AndroidRelease-KmiGeneration-suffix
w      .x         .y       -zzz           -k            -something
```

`w.x-zzz-k` হলো KMI ভার্সন। যেমন, কোনো ডিভাইসের kernel ভার্সন `5.10.101-android12-9-g30979850fc20` হলে তার KMI হলো `5.10-android12-9`। তাত্ত্বিকভাবে, একই KMI-এর অন্য kernel দিয়েও ডিভাইসটি স্বাভাবিকভাবে boot হওয়ার কথা।

::: tip
খেয়াল রাখুন, kernel ভার্সনের SubLevel অংশটি KMI-এর অন্তর্ভুক্ত নয়! অর্থাৎ `5.10.101-android12-9-g30979850fc20` এবং `5.10.137-android12-9-g30979850fc20`-এর KMI একই!
:::

### Security patch level {#security-patch-level}

নতুন Android ডিভাইসগুলোতে anti-rollback ব্যবস্থা থাকতে পারে, যা পুরোনো security patch level-এর boot image ফ্ল্যাশ করতে বাধা দেয়। যেমন, আপনার ডিভাইসের kernel যদি `5.10.101-android12-9-g30979850fc20` হয় এবং security patch level হয় `2023-11`, তাহলে KMI মিলে যাওয়া kernel ফ্ল্যাশ করলেও সেটির security patch level `2023-11`-এর চেয়ে পুরোনো (যেমন `2023-06`) হলে bootloop হতে পারে।

তাই KMI-এর সাথে compatibility বজায় রাখতে সর্বশেষ security patch level-এর kernel ব্যবহার করাই ভালো।

### Kernel ভার্সন বনাম Android ভার্সন {#kernel-version-vs-android-version}

মনে রাখবেন: **Kernel ভার্সন আর Android ভার্সন সব সময় এক হয় না!**

যদি দেখেন আপনার kernel ভার্সন `android12-5.10.101`, অথচ Android সিস্টেমের ভার্সন Android 13 বা অন্য কিছু, তাতে অবাক হওয়ার কিছু নেই। কারণ Android সিস্টেমের ভার্সন নম্বর আর Linux kernel-এর ভার্সন নম্বর এক হতেই হবে এমন নয়। Linux kernel-এর ভার্সন নম্বর সাধারণত **ডিভাইসটি বাজারে আসার সময়** যে Android ভার্সন নিয়ে এসেছিল তার সাথে মেলে। পরে Android সিস্টেম আপগ্রেড করা হলেও kernel ভার্সন সাধারণত বদলায় না। তাই কিছু ফ্ল্যাশ করার আগে **সব সময় kernel ভার্সন দেখে নিন!**

## ভূমিকা {#introduction}

GKI ডিভাইসে KernelSU ঐতিহাসিকভাবে দুটি running mode সাপোর্ট করে এসেছে:

1. `LKM`: মূল kernel না বদলে ডিভাইসের kernel-এ **Loadable Kernel Module** (LKM) লোড করা।
2. `GKI`: ডিভাইসের মূল kernel-কে একটি **Generic Kernel Image** (GKI) দিয়ে বদলে ফেলা।

::: warning
KernelSU v3.0 থেকে GKI image mode-এর অফিসিয়াল সাপোর্ট ও release বিতরণ বন্ধ করা হয়েছে। বর্তমান KernelSU release-গুলোতে সরাসরি ফ্ল্যাশ করার মতো `boot.img` ফাইলের বদলে LKM artifact দেওয়া হয়। সাধারণ ইনস্টলেশনের জন্য LKM mode ব্যবহার করুন। এই পেজের পরের দিকের GKI নির্দেশনাগুলো রাখা হয়েছে শুধু পুরোনো (legacy) রেফারেন্স হিসেবে, তাদের জন্য যারা নিজেরাই নিজেদের kernel image build ও রক্ষণাবেক্ষণ করেন।
:::

প্রেক্ষাপট বোঝানোর জন্য নিচের অংশগুলোতে দুটি mode-ই বর্ণনা করা হয়েছে, তবে বর্তমান KernelSU release-গুলোর জন্য সাপোর্টেড ইনস্টলেশন পদ্ধতি হলো LKM।

### LKM mode {#lkm-mode}

LKM mode-এ ডিভাইসের মূল kernel বদলানো হয় না; বরং loadable kernel মডিউলটি ডিভাইসের kernel-এ লোড করা হয়। LKM mode-এর সুবিধাগুলো হলো:

1. ডিভাইসের মূল kernel বদলায় না। ডিভাইসের মূল kernel নিয়ে আপনার বিশেষ কোনো চাহিদা থাকলে, কিংবা third-party kernel ব্যবহারের পাশাপাশি KernelSU ব্যবহার করতে চাইলে LKM mode ব্যবহার করতে পারেন।
2. আপগ্রেড ও OTA অনেক বেশি সুবিধাজনক। KernelSU আপগ্রেড করার সময় নিজে হাতে ফ্ল্যাশ না করে সরাসরি ম্যানেজার থেকেই ইনস্টল করা যায়। সিস্টেম OTA-র পরেও নিজে হাতে ফ্ল্যাশ না করে সরাসরি দ্বিতীয় slot-এ ইনস্টল করা যায়।
3. কিছু বিশেষ পরিস্থিতির জন্য উপযোগী। যেমন, সাময়িক root permission দিয়েও LKM লোড করা যায়। যেহেতু boot পার্টিশন বদলাতে হয় না, তাই এটি AVB trigger করে না এবং ডিভাইস brick হওয়ার কারণও হয় না।
4. LKM সাময়িকভাবে আনইনস্টল করা যায়। সাময়িকভাবে root access বন্ধ রাখতে চাইলে LKM আনইনস্টল করে দিতে পারেন। এর জন্য পার্টিশন ফ্ল্যাশ করতে হয় না, এমনকি ডিভাইস reboot-ও করতে হয় না। আবার root চালু করতে চাইলে শুধু ডিভাইসটি reboot করুন।

### GKI mode {#gki-mode}

ঐতিহাসিকভাবে GKI mode-এ মূল kernel-কে একটি compatible Generic Kernel Image দিয়ে বদলে ফেলা হতো। KernelSU এখন আর সরাসরি ফ্ল্যাশ করার মতো GKI image প্রকাশ করে না বা অফিসিয়ালি সাপোর্টও করে না। এই mode-এর ঐতিহাসিক সুবিধাগুলো ছিল:

1. সর্বজনীনতা বেশি, অধিকাংশ ডিভাইসের জন্য উপযোগী। যেমন, Samsung-এর KNOX চালু থাকা ডিভাইসে LKM mode কাজ করে না। আবার কিছু কম প্রচলিত, পরিবর্তিত (modified) ডিভাইস আছে যেগুলোতে শুধু GKI mode-ই ব্যবহার করা যায়।
2. অফিসিয়াল ফার্মওয়্যারের ওপর নির্ভর না করেই ব্যবহার করা যায় এবং অফিসিয়াল ফার্মওয়্যার আপডেটের জন্য অপেক্ষাও করতে হয় না; KMI মিললেই ব্যবহার করা যায়।

### কোনটি বেছে নেবেন? {#which-one}

বর্তমান KernelSU release-গুলোর ক্ষেত্রে, আপনার ডিভাইস সাপোর্ট করলে LKM mode ব্যবহার করুন। KernelSU এখন আর সরাসরি ফ্ল্যাশ করার মতো GKI `boot.img` ফাইল প্রকাশ করে না। Emulator, WSA, Waydroid এবং অন্যান্য GKI image ব্যবহারকারীদের নিজেদেরই উপযুক্ত kernel-এ KernelSU build ও ইন্টিগ্রেট করে নিতে হবে।

## LKM ইনস্টলেশন {#lkm-installation}

### অফিসিয়াল ফার্মওয়্যার সংগ্রহ করুন {#get-the-official-firmware}

LKM mode ব্যবহার করতে হলে অফিসিয়াল ফার্মওয়্যার সংগ্রহ করে সেটির ভিত্তিতেই প্যাচ করতে হবে। Third-party kernel ব্যবহার করলে সেই third-party kernel-এর `boot.img`-কেই অফিসিয়াল ফার্মওয়্যার হিসেবে ব্যবহার করতে পারেন।

আপনার ডিভাইসের অফিসিয়াল ফার্মওয়্যার থেকে stock boot image সংগ্রহ করুন। আপনার যদি আগে থেকেই root থাকে বা সাময়িক root পাওয়ার অন্য কোনো উপায় থাকে, তাহলে image নিজে হাতে extract করার দরকার নেই; ম্যানেজারের **Direct install** ব্যবহার করা যাবে। তা না হলে ফার্মওয়্যার থেকে উপযুক্ত `boot.img` বা `init_boot.img` extract করে ম্যানেজারে **Select a file** ব্যবহার করুন।

LKM mode সেই image-টিই প্যাচ করে যেটিতে generic ramdisk থাকে। যেসব ডিভাইসে আলাদা `init_boot` পার্টিশন থাকে (সাধারণত Android 13 বা তার পরের ভার্সন নিয়ে বাজারে আসা ডিভাইস), সেগুলোতে `init_boot.img` প্যাচ করুন; অন্যথায় `boot.img` প্যাচ করুন। শুধু বর্তমানে ইনস্টল থাকা Android ভার্সন দেখে target বেছে নেবেন না—ডিভাইস ও তার stock ফার্মওয়্যারের partition layout দেখে সিদ্ধান্ত নিন।

### ম্যানেজার ব্যবহার করে {#use-the-manager}

ম্যানেজার খুলে ওপরের ডান কোণের ইনস্টলেশন আইকনে ক্লিক করুন, কয়েকটি অপশন দেখা যাবে:

1. Select a file। আপনার ডিভাইসে root privilege না থাকলে এই অপশনটি বেছে নিয়ে আপনার অফিসিয়াল ফার্মওয়্যারটি সিলেক্ট করুন। ম্যানেজার নিজে থেকেই সেটি প্যাচ করে দেবে। এরপর প্যাচ করা ফাইলটি ফ্ল্যাশ করলেই স্থায়ীভাবে root privilege পেয়ে যাবেন।
2. Direct install। আপনার ডিভাইস আগে থেকেই root করা থাকলে এই অপশনটি বেছে নিতে পারেন। ম্যানেজার নিজে থেকেই ডিভাইসের তথ্য সংগ্রহ করবে, উপযুক্ত stock boot image প্যাচ করবে এবং ফ্ল্যাশ করে দেবে। KernelSU আপগ্রেড করার প্রধান উপায়ও এটিই।
3. Install to inactive slot। আপনার ডিভাইস A/B পার্টিশন সাপোর্ট করলে এই অপশনটি বেছে নিতে পারেন। ম্যানেজার নিজে থেকেই অফিসিয়াল ফার্মওয়্যার প্যাচ করে অন্য পার্টিশনে ইনস্টল করে দেবে। এই পদ্ধতি OTA-র পরের ডিভাইসের জন্য উপযোগী; OTA শেষে সরাসরি অন্য পার্টিশনে ইনস্টল করে ডিভাইস restart করলেই হবে।

:::tip Stock boot image-এর ব্যাকআপ
ম্যানেজারের "Direct install" ব্যবহার করলে stock boot (বা init_boot) image-এর ব্যাকআপ স্বয়ংক্রিয়ভাবে নেওয়া হতে পারে, যাতে incremental OTA আপডেটের সময় সেটি সাময়িকভাবে restore করা যায়। মনে রাখবেন, বর্তমান slot আগে থেকেই KernelSU দিয়ে প্যাচ করা না থাকলে তবেই এই ব্যাকআপ তৈরি হয়।
ব্যাকআপ image-এর SHA1 প্যাচ করা boot image-এর ভেতরে সংরক্ষিত থাকে, আর ব্যাকআপ ফাইলটি সেভ হয় `/data/adb/ksu/ksu_backup_$SHA1`-এ।
ম্যানেজারের "Uninstall → Restore stock image" ফিচার ব্যবহার করার সময়, বর্তমানে প্যাচ করা image-এ রেকর্ড থাকা SHA1-এর সাথে মেলে এমন ব্যাকআপ ফাইল থাকলে সেটিই সরাসরি restore করা হবে।
3.3.0 থেকে, root ছাড়া প্রথমবার KernelSU ইনস্টল করার সময় "Select a file" দিয়ে boot image প্যাচ করার পর আপনি "Backup as stock image" বেছে নিতে পারেন। সে ক্ষেত্রে ব্যাকআপ image-টি ম্যানেজারের internal storage-এ রাখা হয়; প্যাচ করা image ফ্ল্যাশ করে boot করার পর প্রথমবার ম্যানেজার খুললে সেই ব্যাকআপ স্বয়ংক্রিয়ভাবে `/data/adb/ksu`-তে সরিয়ে নেওয়া হবে।
:::

### কমান্ড লাইন ব্যবহার করে {#use-the-command-line}

ম্যানেজার ব্যবহার করতে না চাইলে কমান্ড লাইন দিয়েও LKM ইনস্টল করতে পারেন। KernelSU-এর দেওয়া `ksud` টুলটি দিয়ে দ্রুত অফিসিয়াল ফার্মওয়্যার প্যাচ করে এরপর ফ্ল্যাশ করা যায়।

এই টুলটি macOS, Linux ও Windows সাপোর্ট করে। [GitHub Release](https://github.com/tiann/KernelSU/releases) থেকে আপনার প্ল্যাটফর্মের ভার্সনটি ডাউনলোড করে নিতে পারেন।

ব্যবহার: `ksud boot-patch`; নির্দিষ্ট অপশনগুলোর জন্য কমান্ড লাইনের help দেখে নিতে পারেন।

```sh
oriole:/ # ksud boot-patch -h
Patch boot or init_boot images to apply KernelSU

Usage: ksud boot-patch [OPTIONS]

Options:
  -b, --boot <BOOT>              Boot image path. If not specified, it will try to find the boot image automatically
  -k, --kernel <KERNEL>          Kernel image path to be replaced
  -m, --module <MODULE>          LKM module path to be replaced. If not specified, the built-in module will be used
  -i, --init <INIT>              init to be replaced
  -u, --ota                      Will use another slot if the boot image is not specified
  -f, --flash                    Flash it to boot partition after patch
  -o, --out <OUT>                Output path. If not specified, the current directory will be used
      --magiskboot <MAGISKBOOT>  magiskboot path. If not specified, the built-in version will be used
      --kmi <KMI>                KMI version. If specified, the indicated KMI will be used
  -h, --help                     Print help
```

কয়েকটি অপশনের ব্যাখ্যা দেওয়া দরকার:

1. `--magiskboot` অপশন দিয়ে magiskboot-এর path নির্দিষ্ট করে দেওয়া যায়। নির্দিষ্ট করা না হলে ksud সেটি environment variable-এ খুঁজবে। magiskboot কীভাবে পাবেন জানা না থাকলে [এখানে](#patch-boot-image) দেখুন।
2. `--kmi` অপশন দিয়ে `KMI` ভার্সন নির্দিষ্ট করে দেওয়া যায়। আপনার ডিভাইসের kernel-এর নাম KMI specification অনুসরণ না করলে এই অপশন দিয়ে সেটি বলে দিতে পারেন।

সবচেয়ে প্রচলিত ব্যবহার হলো:

```sh
ksud boot-patch -b <boot.img> --kmi android13-5.10
```

## Legacy GKI mode ইনস্টলেশন {#legacy-gki-mode-installation}

::: warning
KernelSU v3.0 ও তার পরের ভার্সনগুলো GKI image-mode-এর `boot.img` artifact আর অফিসিয়ালি সাপোর্ট বা প্রকাশ করে না। নিচের অংশগুলোতে পুরোনো GKI workflow বর্ণনা করা হয়েছে; পুরোনো কোনো release নিয়ে বা নিজের build ও রক্ষণাবেক্ষণ করা kernel image নিয়ে কাজ করার সময় এগুলো এখনো কাজে লাগতে পারে। তবে এগুলো বর্তমানে প্রস্তাবিত ইনস্টলেশন পদ্ধতি নয়।
:::

Legacy GKI workflow-গুলোর মধ্যে ছিল fastboot, kernel ফ্ল্যাশ করার অ্যাপ, নিজে হাতে image repack করা এবং custom Recovery।

## GKI boot image দিয়ে ইনস্টল {#install-with-a-gki-boot-image}

এই অংশটি শুধু তখনই প্রযোজ্য যখন আপনার কাছে আগে থেকেই KernelSU যুক্ত একটি compatible GKI boot image আছে, যেমন পুরোনো কোনো KernelSU release থেকে নেওয়া বা নিজের build করা image। বর্তমান KernelSU release-গুলোতে সরাসরি ফ্ল্যাশ করার মতো `boot.img` ফাইল দেওয়া হয় না।

### সঠিক boot.img খুঁজে নিন {#find-proper-boot-img}

একটি GKI boot image-কে অবশ্যই ডিভাইসের KMI, security patch-এর শর্ত এবং boot-image layout-এর সাথে মিলতে হবে। পুরোনো কোনো KernelSU release-এর image ব্যবহার করলে, কিংবা নিজের build করা image repack করলে, ফ্ল্যাশ করার আগে এই বিষয়গুলো সাবধানে যাচাই করে নিন।

Kernel-এর compression format-ও ডিভাইস যা আশা করে তার সাথে মিলতে হবে (যেমন `lz4`, `gz`, অথবা uncompressed)। Incompatible image বা compression format ব্যবহার করলে bootloop হতে পারে।

::: info BOOT.IMG-এর COMPRESSION FORMAT
1. আপনার মূল boot.img-এর compression format জানতে magiskboot ব্যবহার করতে পারেন। বিকল্প হিসেবে, কমিউনিটিতে একই মডেলের ডিভাইস ব্যবহার করেন এমন সদস্য বা ডেভেলপারদের কাছেও জিজ্ঞেস করতে পারেন। তা ছাড়া kernel-এর compression format সাধারণত বদলায় না, তাই কোনো একটি compression format দিয়ে সফলভাবে boot করতে পারলে পরেও সেই format-টিই চেষ্টা করতে পারেন।
2. Xiaomi ডিভাইসে সাধারণত `gz` বা `uncompressed` ব্যবহৃত হয়।
3. Pixel ডিভাইসের ক্ষেত্রে নিচের নির্দেশনা অনুসরণ করুন:
:::

### ডিভাইসে boot.img ফ্ল্যাশ করুন {#flash-boot-img-to-device}

`adb` দিয়ে ডিভাইস কানেক্ট করুন, এরপর `adb reboot bootloader` চালিয়ে fastboot mode-এ যান এবং এই কমান্ড দিয়ে KernelSU ফ্ল্যাশ করুন:

```sh
fastboot flash boot boot.img
```

::: info
আপনার ডিভাইস `fastboot boot` সাপোর্ট করলে, আগে `fastboot boot boot.img` দিয়ে boot.img ব্যবহার করে সিস্টেম boot করার চেষ্টা করে দেখতে পারেন। অপ্রত্যাশিত কিছু ঘটলে আবার restart করলেই ডিভাইস স্বাভাবিকভাবে boot হবে।
:::

### Reboot {#reboot}

ফ্ল্যাশ শেষ হলে ডিভাইসটি reboot করুন:

```sh
fastboot reboot
```

## Kernel Flasher দিয়ে ইনস্টল {#install-with-kernel-flasher}

ধাপগুলো:

1. AnyKernel3 ZIP ডাউনলোড করুন। কোন ফাইলটি ডাউনলোড করতে হবে বুঝতে না পারলে এই ডকুমেন্টের [KMI](#kmi) এবং [Security patch level](#security-patch-level) অংশের বর্ণনা মনোযোগ দিয়ে পড়ুন।
2. Kernel Flasher অ্যাপ খুলে প্রয়োজনীয় root permission দিন, এরপর ডাউনলোড করা AnyKernel3 ZIP দিয়ে ফ্ল্যাশ করুন।

এই পদ্ধতিতে Kernel Flasher অ্যাপের root permission থাকা লাগে। তা নিচের উপায়গুলোতে পাওয়া যেতে পারে:

1. আপনার ডিভাইস root করা আছে। যেমন, আপনি আগেই KernelSU ইনস্টল করেছেন এবং সর্বশেষ ভার্সনে আপগ্রেড করতে চান, অথবা অন্য কোনো পদ্ধতিতে (যেমন Magisk) root করেছেন।
2. আপনার ডিভাইস root করা না থাকলেও যদি `fastboot boot boot.img` সাপোর্ট করে, তাহলে নিজের build করা বা অন্য কোনোভাবে পাওয়া KernelSU যুক্ত একটি compatible image দিয়ে সাময়িকভাবে boot করে এরপর kernel ফ্ল্যাশ করার অ্যাপটি ব্যবহার করতে পারেন। বর্তমান KernelSU release-গুলোতে এ ধরনের GKI image প্রকাশ করা হয় না।

এ কাজে ব্যবহার করা যায় এমন কয়েকটি kernel ফ্ল্যাশ করার অ্যাপ:

1. [Kernel Flasher](https://github.com/capntrips/KernelFlasher/releases)
2. [Franco Kernel Manager](https://play.google.com/store/apps/details?id=com.franco.kernel)
3. [Ex Kernel Manager](https://play.google.com/store/apps/details?id=flar2.exkernelmanager)

দ্রষ্টব্য: KernelSU আপগ্রেড করার সময় এই পদ্ধতিটি বেশি সুবিধাজনক এবং কম্পিউটার ছাড়াই করা যায় (আগে ব্যাকআপ নিয়ে নিন)।

## নিজে হাতে boot.img প্যাচ করা {#patch-boot-image}

কিছু ডিভাইসে boot.img-এর format `lz4`, `gz` ও `uncompressed`-এর মতো প্রচলিত নয়। এর একটি পরিচিত উদাহরণ Pixel, যেখানে boot.img `lz4_legacy` format-এ compress করা থাকে, আর ramdisk থাকতে পারে `gz`-এ, কিংবা সেটিও `lz4_legacy`-তে compress করা। বর্তমানে KernelSU-এর দেওয়া boot.img সরাসরি ফ্ল্যাশ করলে ডিভাইসটি boot না-ও হতে পারে। এ ক্ষেত্রে নিজে হাতে boot.img প্যাচ করে কাজটি করা যায়।

Image প্যাচ করার জন্য সব সময় `magiskboot` ব্যবহার করারই পরামর্শ দেওয়া হয়। এর দুটি উপায় আছে:

1. [magiskboot](https://github.com/topjohnwu/Magisk/releases)
2. [magiskboot_build](https://github.com/ookiineko/magiskboot_build/releases/tag/last-ci)

`magiskboot`-এর অফিসিয়াল build শুধু Android ডিভাইসে চলে; PC-তে চালাতে চাইলে দ্বিতীয় অপশনটি চেষ্টা করতে পারেন।

::: tip
আপাতত Android-Image-Kitchen ব্যবহার না করাই ভালো, কারণ এটি boot metadata (যেমন security patch level) ঠিকভাবে handle করে না। ফলে কিছু ডিভাইসে এটি কাজ না-ও করতে পারে।
:::

### প্রস্তুতি {#preparation}

1. আপনার ডিভাইসের stock boot.img সংগ্রহ করুন। এটি ডিভাইস নির্মাতার কাছ থেকে পাওয়া যাবে। এ জন্য [payload-dumper-go](https://github.com/ssut/payload-dumper-go) লাগতে পারে।
2. KernelSU-এর দেওয়া AnyKernel3 ZIP ফাইলগুলোর মধ্যে আপনার ডিভাইসের KMI ভার্সনের সাথে মেলে এমনটি ডাউনলোড করুন। এ জন্য [custom Recovery দিয়ে ইনস্টল](#install-with-custom-recovery) দেখতে পারেন।
3. AnyKernel3 প্যাকেজটি unpack করে `Image` ফাইলটি বের করুন; এটিই KernelSU-এর kernel ফাইল।

### Android ডিভাইসে magiskboot ব্যবহার {#using-magiskboot-on-Android-devices}

1. [GitHub Releases](https://github.com/topjohnwu/Magisk/releases) থেকে সর্বশেষ Magisk ডাউনলোড করুন।
2. `Magisk-*(version).apk`-এর নাম বদলে `Magisk-*.zip` করুন এবং unzip করুন।
3. ADB দিয়ে `Magisk-*/lib/arm64-v8a/libmagiskboot.so` ডিভাইসে push করুন: `adb push Magisk-*/lib/arm64-v8a/libmagiskboot.so /data/local/tmp/magiskboot`
4. Stock boot.img এবং AnyKernel3-এর Image ডিভাইসে push করুন।
5. ADB shell-এ ঢুকে `cd /data/local/tmp/` চালিয়ে ডিরেক্টরিটিতে যান, এরপর `chmod +x magiskboot` চালান।
6. ADB shell-এ ঢুকে `cd /data/local/tmp/` চালিয়ে ডিরেক্টরিটিতে যান, এরপর `boot.img` unpack করতে `./magiskboot unpack boot.img` চালান; একটি `kernel` ফাইল পাবেন, এটিই আপনার stock kernel।
7. এই কমান্ড চালিয়ে `kernel`-কে `Image` দিয়ে বদলে দিন: `mv -f Image kernel`।
8. Boot image repack করতে `./magiskboot repack boot.img` চালান; একটি `new-boot.img` ফাইল পাবেন, fastboot দিয়ে এই ফাইলটি ডিভাইসে ফ্ল্যাশ করুন।

### Windows/macOS/Linux PC-তে magiskboot ব্যবহার {#using-magiskboot-on-PC}

1. [magiskboot_build](https://github.com/ookiineko/magiskboot_build/releases/tag/last-ci) থেকে আপনার OS-এর জন্য উপযুক্ত `magiskboot` binary ডাউনলোড করুন।
2. PC-তে stock `boot.img` এবং `Image` প্রস্তুত রাখুন।
3. `chmod +x magiskboot` চালান।
4. সংশ্লিষ্ট ডিরেক্টরিতে গিয়ে `boot.img` unpack করতে `./magiskboot unpack boot.img` চালান; একটি `kernel` ফাইল পাবেন, এটিই আপনার stock kernel।
5. এই কমান্ড চালিয়ে `kernel`-কে `Image` দিয়ে বদলে দিন: `mv -f Image kernel`।
6. Boot image repack করতে `./magiskboot repack boot.img` চালান; একটি `new-boot.img` ফাইল পাবেন, fastboot দিয়ে এই ফাইলটি ডিভাইসে ফ্ল্যাশ করুন।

::: info
অফিসিয়াল `magiskboot` `Linux` environment-এ স্বাভাবিকভাবেই চলে; আপনি Linux ব্যবহারকারী হলে অফিসিয়াল build-টিই ব্যবহার করতে পারেন।
:::

## Custom Recovery দিয়ে ইনস্টল {#install-with-custom-recovery}

পূর্বশর্ত: আপনার ডিভাইসে TWRP-এর মতো একটি custom Recovery থাকতে হবে। আপনার ডিভাইসের জন্য কোনো custom Recovery না থাকলে অন্য পদ্ধতি ব্যবহার করুন।

ধাপগুলো:

1. [GitHub Releases](https://github.com/tiann/KernelSU/releases) থেকে `AnyKernel3` দিয়ে শুরু হওয়া ZIP প্যাকেজগুলোর মধ্যে আপনার ডিভাইসের ভার্সনের সাথে মেলে এমনটি ডাউনলোড করুন। যেমন, ডিভাইসের kernel ভার্সন `android12-5.10.66` হলে আপনাকে `AnyKernel3-android12-5.10.66_yyyy-MM.zip` ফাইলটি ডাউনলোড করতে হবে (এখানে `yyyy` হলো বছর এবং `MM` হলো মাস)।
2. ডিভাইসটি TWRP-তে reboot করুন।
3. ADB দিয়ে AnyKernel3-*.zip ফাইলটি ডিভাইসের `/sdcard`-এ রাখুন এবং TWRP GUI থেকে সেটি ইনস্টল করুন, অথবা সরাসরি `adb sideload AnyKernel-*.zip` চালিয়েও ইনস্টল করতে পারেন।

দ্রষ্টব্য: TWRP ব্যবহার করলে এই পদ্ধতি যেকোনো ইনস্টলেশনের জন্যই উপযোগী (প্রথমবার ইনস্টল হোক বা পরবর্তী আপগ্রেড)।

## অন্যান্য পদ্ধতি {#other-methods}

আসলে এই সব ইনস্টলেশন পদ্ধতির মূল ভাবনা একটাই: **মূল kernel-কে KernelSU-এর দেওয়া kernel দিয়ে বদলে ফেলা**। এটুকু করা গেলেই ইনস্টল করা সম্ভব। আরও কিছু সম্ভাব্য পদ্ধতি নিচে দেওয়া হলো:

1. প্রথমে Magisk ইনস্টল করুন, Magisk-এর মাধ্যমে root privilege নিন, এরপর Kernel Flasher দিয়ে KernelSU-এর AnyKernel3 ZIP ফ্ল্যাশ করুন।
2. PC-তে যেকোনো flashing toolkit ব্যবহার করে KernelSU-এর দেওয়া kernel ফ্ল্যাশ করুন।

তবে এতে কাজ না হলে `magiskboot` পদ্ধতিটি চেষ্টা করুন।

## ইনস্টলেশনের পর: মডিউল সাপোর্ট {#post-installation-module-support}

::: warning সিস্টেম ফাইল পরিবর্তনের জন্য METAMODULE
`/system`-এর ফাইল পরিবর্তন করে এমন মডিউল ব্যবহার করতে চাইলে KernelSU ইনস্টল করার পর আপনাকে একটি **metamodule** ইনস্টল করতে হবে। যেসব মডিউল শুধু script, sepolicy বা system.prop ব্যবহার করে, সেগুলো metamodule ছাড়াই কাজ করে।
:::

**`/system` পরিবর্তনের সাপোর্ট পেতে** [Metamodule গাইড](metamodule.md) দেখুন, যেখান থেকে আপনি:
- বুঝতে পারবেন metamodule কী এবং কেন এগুলো দরকার
- অফিসিয়াল `meta-overlayfs` metamodule ইনস্টল করতে পারবেন
- অন্যান্য metamodule অপশন সম্পর্কে জানতে পারবেন
