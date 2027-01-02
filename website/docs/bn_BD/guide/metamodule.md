---
description: Metamodule হলো প্লাগেবল KernelSU মডিউল, যা সাধারণ মডিউলগুলো কীভাবে মাউন্ট ও ইনস্টল হবে তা নিয়ন্ত্রণ করে। meta-overlayfs-এর মতো একটি metamodule কীভাবে ব্যবহার করবেন বা নিজেরটি কীভাবে বানাবেন তা জানুন।
---

# Metamodule {#metamodule}

Metamodule হলো KernelSU-এর একটি যুগান্তকারী ফিচার, যা মডিউল সিস্টেমের গুরুত্বপূর্ণ সক্ষমতাগুলোকে core থেকে সরিয়ে প্লাগেবল মডিউলের হাতে তুলে দেয়। আর্কিটেকচারের এই পরিবর্তন KernelSU-এর স্থিতিশীলতা ও নিরাপত্তা বজায় রেখেই মডিউল ইকোসিস্টেমে উদ্ভাবনের আরও বড় সম্ভাবনা খুলে দেয়।

## Metamodule কী? {#what-is-a-metamodule}

Metamodule হলো একটি বিশেষ ধরনের KernelSU মডিউল, যা মডিউল সিস্টেমের জন্য মূল পরিকাঠামোগত কার্যকারিতা জোগায়। সাধারণ মডিউল যেখানে সিস্টেম ফাইল পরিবর্তন করে, সেখানে metamodule নিয়ন্ত্রণ করে সাধারণ মডিউলগুলো *কীভাবে* ইনস্টল ও মাউন্ট হবে।

Metamodule একটি প্লাগইন-ভিত্তিক এক্সটেনশন মেকানিজম, যার মাধ্যমে KernelSU-এর মডিউল ম্যানেজমেন্ট পরিকাঠামো পুরোপুরি কাস্টমাইজ করা যায়। মাউন্ট ও ইনস্টলেশনের লজিক metamodule-এর হাতে ছেড়ে দেওয়ায় KernelSU নিজে সহজে ধরা পড়ার মতো ভঙ্গুর একটি detection point হয়ে ওঠা এড়াতে পারে, আবার বিচিত্র সব বাস্তবায়ন কৌশলের পথও খোলা থাকে।

**মূল বৈশিষ্ট্য:**

- **পরিকাঠামোগত ভূমিকা**: Metamodule এমন সেবা দেয় যার ওপর সাধারণ মডিউলগুলো নির্ভর করে
- **একটিই instance**: একসাথে কেবল একটি metamodule ইনস্টল করা যায়
- **অগ্রাধিকারভিত্তিক এক্সিকিউশন**: Metamodule-এর script সাধারণ মডিউলের script-এর আগে চলে
- **বিশেষ hook**: ইনস্টলেশন, মাউন্টিং ও cleanup-এর জন্য তিনটি hook script দেয়

## Metamodule কেন? {#why-metamodules}

প্রচলিত root সমাধানগুলো মাউন্টের লজিক তাদের core-এর ভেতরেই গেঁথে রাখে, ফলে সেগুলো শনাক্ত করা সহজ হয় এবং সেগুলোকে এগিয়ে নেওয়া কঠিন হয়। KernelSU-এর metamodule আর্কিটেকচার দায়িত্ব পৃথকীকরণের (separation of concerns) মাধ্যমে এই সমস্যাগুলোর সমাধান করে।

**কৌশলগত সুবিধা:**

- **শনাক্ত হওয়ার সুযোগ কম**: KernelSU নিজে কোনো মাউন্ট করে না, ফলে শনাক্ত করার উপায় (detection vector) কমে যায়
- **স্থিতিশীলতা**: Core স্থিতিশীল থাকে, অথচ মাউন্টের বাস্তবায়নগুলো এগিয়ে যেতে পারে
- **উদ্ভাবন**: KernelSU fork না করেই কমিউনিটি বিকল্প মাউন্ট কৌশল তৈরি করতে পারে
- **পছন্দের স্বাধীনতা**: ব্যবহারকারী নিজের প্রয়োজনের সাথে সবচেয়ে মানানসই বাস্তবায়নটি বেছে নিতে পারেন

**মাউন্টিংয়ে নমনীয়তা:**

- **কোনো মাউন্ট নয়**: যাঁরা শুধু mountless মডিউল ব্যবহার করেন, তাঁরা মাউন্টের বাড়তি চাপ (overhead) পুরোপুরি এড়াতে পারেন
- **OverlayFS মাউন্টিং**: read-write layer সাপোর্টসহ প্রচলিত পদ্ধতি (`meta-overlayfs`-এর মাধ্যমে)
- **Magic mount**: অ্যাপের সাথে আরও ভালো সামঞ্জস্যের জন্য Magisk-সামঞ্জস্যপূর্ণ মাউন্টিং
- **কাস্টম বাস্তবায়ন**: FUSE-ভিত্তিক overlay, কাস্টম VFS mount, অথবা সম্পূর্ণ নতুন কোনো পদ্ধতি

**মাউন্টিংয়ের বাইরেও:**

- **সম্প্রসারণযোগ্যতা**: KernelSU-এর core পরিবর্তন না করেই kernel module সাপোর্টের মতো ফিচার যোগ করা যায়
- **মডুলারিটি**: KernelSU-এর রিলিজের ওপর নির্ভর না করে বাস্তবায়নগুলো আলাদাভাবে আপডেট করা যায়
- **কাস্টমাইজেশন**: নির্দিষ্ট ডিভাইস বা ব্যবহারের ক্ষেত্রের জন্য বিশেষায়িত সমাধান তৈরি করা যায়

::: warning গুরুত্বপূর্ণ
কোনো metamodule ইনস্টল করা না থাকলে মডিউলগুলো মাউন্ট হবে **না**। নতুন করে KernelSU ইনস্টল করার পর মডিউল কাজ করাতে হলে একটি metamodule (যেমন `meta-overlayfs`) ইনস্টল করতে হবে।
:::

## ব্যবহারকারীদের জন্য {#for-users}

### Metamodule ইনস্টল করা {#installing-a-metamodule}

সাধারণ মডিউলের মতো একই উপায়ে metamodule ইনস্টল করুন:

1. Metamodule-এর ZIP ফাইল ডাউনলোড করুন (যেমন `meta-overlayfs.zip`)
2. KernelSU ম্যানেজার অ্যাপ খুলুন
3. Floating action button-এ (➕) ট্যাপ করুন
4. Metamodule-এর ZIP ফাইলটি বেছে নিন
5. ডিভাইস রিবুট করুন

`meta-overlayfs` metamodule হলো অফিসিয়াল reference implementation, যা ext4 image সাপোর্টসহ প্রচলিত overlayfs-ভিত্তিক মডিউল মাউন্টিং দেয়।

### সক্রিয় metamodule দেখে নেওয়া {#checking-active-metamodule}

এই মুহূর্তে কোন metamodule সক্রিয় আছে তা KernelSU ম্যানেজার অ্যাপের Module পেজে দেখে নিতে পারেন। সক্রিয় metamodule-টি আপনার মডিউল তালিকায় তার বিশেষ চিহ্নসহ দেখানো হবে।

### Metamodule আনইনস্টল করা {#uninstalling-a-metamodule}

::: danger সতর্কতা
Metamodule আনইনস্টল করলে তার প্রভাব **সব** মডিউলের ওপর পড়বে। সরিয়ে ফেলার পর আপনি আরেকটি metamodule ইনস্টল না করা পর্যন্ত মডিউলগুলো আর মাউন্ট হবে না।
:::

আনইনস্টল করতে:

1. KernelSU ম্যানেজার খুলুন
2. মডিউল তালিকায় metamodule-টি খুঁজে নিন
3. Uninstall-এ ট্যাপ করুন (একটি বিশেষ সতর্কবার্তা দেখতে পাবেন)
4. কাজটি নিশ্চিত করুন
5. ডিভাইস রিবুট করুন

আনইনস্টল করার পর মডিউলগুলো সচল রাখতে চাইলে আরেকটি metamodule ইনস্টল করে নিন।

### একটিমাত্র metamodule-এর সীমাবদ্ধতা {#single-metamodule-constraint}

একসাথে কেবল একটি metamodule ইনস্টল করা যায়। দ্বিতীয় একটি metamodule ইনস্টল করতে গেলে সংঘাত এড়াতে KernelSU সেই ইনস্টলেশন আটকে দেবে।

Metamodule বদলাতে:

1. সব সাধারণ মডিউল আনইনস্টল করুন
2. বর্তমান metamodule আনইনস্টল করুন
3. রিবুট করুন
4. নতুন metamodule ইনস্টল করুন
5. আপনার সাধারণ মডিউলগুলো আবার ইনস্টল করুন
6. আবার রিবুট করুন

## মডিউল ডেভেলপারদের জন্য {#for-module-developers}

আপনি যদি সাধারণ KernelSU মডিউল তৈরি করেন, তাহলে metamodule নিয়ে খুব একটা ভাবতে হবে না। ব্যবহারকারীর ডিভাইসে সামঞ্জস্যপূর্ণ একটি metamodule (যেমন `meta-overlayfs`) ইনস্টল থাকলেই আপনার মডিউল কাজ করবে।

**যা জানা দরকার:**

- **মাউন্টের জন্য metamodule লাগে**: ব্যবহারকারীর ডিভাইসে মাউন্টিং সুবিধা দেয় এমন একটি metamodule ইনস্টল থাকলে তবেই আপনার মডিউলের `system` ডিরেক্টরি মাউন্ট হবে
- **কোডে কোনো পরিবর্তন লাগবে না**: বিদ্যমান মডিউলগুলো কোনো পরিবর্তন ছাড়াই কাজ করতে থাকবে

::: tip
আপনি যদি Magisk মডিউল ডেভেলপমেন্টের সাথে পরিচিত হন, তাহলে metamodule ইনস্টল থাকলে আপনার মডিউল KernelSU-তেও একইভাবে কাজ করবে, কারণ এটি Magisk-সামঞ্জস্যপূর্ণ মাউন্টিং দেয়।
:::

## Metamodule ডেভেলপারদের জন্য {#for-metamodule-developers}

Metamodule তৈরি করে আপনি KernelSU কীভাবে মডিউল ইনস্টল, মাউন্ট ও আনইনস্টল করবে তা কাস্টমাইজ করতে পারেন।

### মৌলিক শর্ত {#basic-requirements}

Metamodule চেনা যায় তার `module.prop`-এর একটি বিশেষ property দিয়ে:

```txt
id=meta-example
name=My Custom Metamodule
version=1.0
versionCode=1
author=Your Name
description=Custom module mounting implementation
metamodule=1
```

**মূল শর্ত:**

- `metamodule=1` (অথবা `metamodule=true`) property-টি একে metamodule হিসেবে চিহ্নিত করে। এই property না থাকলে মডিউলটিকে সাধারণ মডিউল হিসেবে গণ্য করা হবে।
- **নামকরণের রীতি**: আপনার metamodule-এর ID `meta-` দিয়ে শুরু করার জন্য জোরালো পরামর্শ দেওয়া হচ্ছে (যেমন `meta-overlayfs`, `meta-magicmount`, `meta-custom`)। এতে ব্যবহারকারীরা সহজে metamodule চিনতে পারেন এবং সাধারণ মডিউলের সাথে নামের সংঘাত এড়ানো যায়।

### ফাইলের কাঠামো {#file-structure}

একটি metamodule-এর কাঠামো:

```txt
meta-example/
├── module.prop              (must include metamodule=1)
│
│      *** Metamodule-specific hooks ***
├── metamount.sh             (optional: custom mount handler)
├── metainstall.sh           (optional: installation hook for regular modules)
├── metauninstall.sh         (optional: cleanup hook for regular modules)
│
│      *** Standard module files (all optional) ***
├── customize.sh             (installation customization)
├── post-fs-data.sh          (post-fs-data stage script)
├── service.sh               (late_start service script)
├── boot-completed.sh        (boot completed script)
├── uninstall.sh             (metamodule's own uninstallation script)
└── [any additional files]
```

Metamodule তার বিশেষ metamodule hook-গুলোর পাশাপাশি মডিউলের সব স্ট্যান্ডার্ড ফিচারও (lifecycle script ইত্যাদি) ব্যবহার করতে পারে।

### Hook script {#hook-scripts}

Metamodule সর্বোচ্চ তিনটি বিশেষ hook script দিতে পারে:

#### 1. metamount.sh - Mount handler {#_1-metamount-sh-mount-handler}

**উদ্দেশ্য**: Boot-এর সময় মডিউলগুলো কীভাবে মাউন্ট হবে তা নিয়ন্ত্রণ করে।

**কখন চলে**: নিচে [এক্সিকিউশনের ক্রম](#execution-order) দেখুন।

**এনভায়রনমেন্ট ভেরিয়েবল:**

- `MODDIR`: Metamodule-এর ডিরেক্টরির path (যেমন `/data/adb/modules/meta-example`)
- KernelSU-এর সব স্ট্যান্ডার্ড এনভায়রনমেন্ট ভেরিয়েবল

**দায়িত্ব:**

- চালু থাকা সব মডিউল systemless উপায়ে মাউন্ট করা
- `skip_mount` flag আছে কি না দেখা
- মডিউল-নির্দিষ্ট মাউন্টের প্রয়োজনগুলো সামলানো

::: danger অত্যাবশ্যক শর্ত
Mount অপারেশন চালানোর সময় source/device name **অবশ্যই** `"KSU"` সেট করতে হবে। এটি দিয়েই বোঝা যায় যে mount-গুলো KernelSU-এর।

**উদাহরণ (সঠিক):**

```sh
mount -t overlay -o lowerdir=/lower,upperdir=/upper,workdir=/work KSU /target
```

**আধুনিক mount API-এর ক্ষেত্রে** source string সেট করুন:

```rust
fsconfig_set_string(fs, "source", "KSU")?;
```

KernelSU যাতে তার mount-গুলো ঠিকভাবে শনাক্ত ও ম্যানেজ করতে পারে, সে জন্য এটি অপরিহার্য।
:::

**উদাহরণ script:**

```sh
#!/system/bin/sh
MODDIR="${0%/*}"

# উদাহরণ: সরল bind mount বাস্তবায়ন
for module in /data/adb/modules/*; do
    if [ -f "$module/disable" ] || [ -f "$module/skip_mount" ]; then
        continue
    fi

    if [ -d "$module/system" ]; then
        # source=KSU দিয়ে মাউন্ট করুন (আবশ্যক!)
        mount -o bind,dev=KSU "$module/system" /system
    fi
done
```

#### 2. metainstall.sh - Installation hook {#_2-metainstall-sh-installation-hook}

**উদ্দেশ্য**: সাধারণ মডিউলগুলো কীভাবে ইনস্টল হবে তা কাস্টমাইজ করা।

**কখন চলে**: মডিউল ইনস্টলেশনের সময়, ফাইলগুলো extract হওয়ার পরে কিন্তু ইনস্টলেশন শেষ হওয়ার আগে। বিল্ট-ইন ইনস্টলার এই script-টি **source** করে (execute করে না), ঠিক `customize.sh` যেভাবে কাজ করে।

**এনভায়রনমেন্ট ভেরিয়েবল ও ফাংশন:**

এই script বিল্ট-ইন `install.sh`-এর সব ভেরিয়েবল ও ফাংশন পেয়ে যায়:

- **ভেরিয়েবল**: `MODPATH`, `TMPDIR`, `ZIPFILE`, `ARCH`, `API`, `IS64BIT`, `KSU`, `KSU_VER`, `KSU_VER_CODE`, `KSU_UAPI_VER`, `KSU_RUNTIME_MODE`, `KSU_LATE_LOAD`, `BOOTMODE` ইত্যাদি
- **ফাংশন**:
  - `ui_print <msg>` - কনসোলে মেসেজ প্রিন্ট করে
  - `abort <msg>` - Error প্রিন্ট করে ইনস্টলেশন বন্ধ করে দেয়
  - `set_perm <target> <owner> <group> <permission> [context]` - ফাইলের permission সেট করে
  - `set_perm_recursive <directory> <owner> <group> <dirpermission> <filepermission> [context]` - Recursive-ভাবে permission সেট করে
  - `install_module` - বিল্ট-ইন মডিউল ইনস্টলেশন প্রক্রিয়া চালায়

**ব্যবহারের ক্ষেত্র:**

- বিল্ট-ইন ইনস্টলেশনের আগে বা পরে মডিউলের ফাইল প্রসেস করা (প্রস্তুত হলে `install_module` কল করুন)
- মডিউলের ফাইল সরানো
- মডিউলের সামঞ্জস্য যাচাই করা
- বিশেষ ডিরেক্টরি কাঠামো তৈরি করা
- মডিউল-নির্দিষ্ট রিসোর্স initialize করা

**দ্রষ্টব্য**: Metamodule নিজে ইনস্টল হওয়ার সময় এই script কল করা হয় **না**।

**Hot install**: `metainstall.sh` শেষ হয়ে ফিরে আসার পর KernelSU নিজেই [hot install](module.md#hot-install) অনুরোধগুলো প্রয়োগ করে। আপনার metamodule যদি নিজস্ব hot install বাস্তবায়ন করে থাকে, তাহলে `KSU_HAS_HOT_INSTALL`-এর মান `true` হলে সেটি বাদ দিন।

#### 3. metauninstall.sh - Cleanup hook {#_3-metauninstall-sh-cleanup-hook}

**উদ্দেশ্য**: সাধারণ মডিউল আনইনস্টল করার সময় রিসোর্স পরিষ্কার করা।

**কখন চলে**: মডিউল আনইনস্টলের সময়, মডিউলের ডিরেক্টরি মুছে ফেলার আগে।

**এনভায়রনমেন্ট ভেরিয়েবল:**

- `MODULE_ID`: যে মডিউলটি আনইনস্টল হচ্ছে তার ID

**ব্যবহারের ক্ষেত্র:**

- ফাইল প্রসেস করা
- Symlink পরিষ্কার করা
- বরাদ্দ করা রিসোর্স ছেড়ে দেওয়া
- অভ্যন্তরীণ tracking আপডেট করা

**উদাহরণ script:**

```sh
#!/system/bin/sh
# সাধারণ মডিউল আনইনস্টল করার সময় কল করা হয়
[ -n "$MODULE_ID" ] || exit 1
IMG_MNT="/data/adb/metamodule/mnt"

# Image থেকে মডিউলের ফাইল মুছে ফেলা
if [ -d "$IMG_MNT/$MODULE_ID" ]; then
    rm -rf "$IMG_MNT/$MODULE_ID"
fi
```

### এক্সিকিউশনের ক্রম {#execution-order}

Metamodule ডেভেলপমেন্টের জন্য boot-এর সময়কার এক্সিকিউশনের ক্রম বোঝা অত্যন্ত জরুরি:

```txt
post-fs-data stage:
  1. Common post-fs-data.d scripts execute
  2. Prune modules, restorecon, load sepolicy.rule
  3. Metamodule's post-fs-data.sh executes (if exists)
  4. Regular modules' post-fs-data.sh execute
  5. Load system.prop
  6. Metamodule's metamount.sh executes
     └─> Mounts all modules systemlessly
  7. post-mount.d stage runs
     - Common post-mount.d scripts
     - Metamodule's post-mount.sh (if exists)
     - Regular modules' post-mount.sh

service stage:
  1. Common service.d scripts execute
  2. Metamodule's service.sh executes (if exists)
  3. Regular modules' service.sh execute

boot-completed stage:
  1. Common boot-completed.d scripts execute
  2. Metamodule's boot-completed.sh executes (if exists)
  3. Regular modules' boot-completed.sh execute
```

**মূল বিষয়:**

- `metamount.sh` চলে সব post-fs-data script-এর (metamodule ও সাধারণ মডিউল দুটোরই) **পরে**
- Metamodule-এর lifecycle script (`post-fs-data.sh`, `service.sh`, `boot-completed.sh`) সবসময় সাধারণ মডিউলের script-এর আগে চলে
- `.d` ডিরেক্টরিগুলোর common script চলে metamodule script-এর আগে
- `post-mount` ধাপ চলে মাউন্টিং সম্পন্ন হওয়ার পর

### Symlink মেকানিজম {#symlink-mechanism}

Metamodule ইনস্টল করা হলে KernelSU একটি symlink তৈরি করে:

```sh
/data/adb/metamodule -> /data/adb/modules/<metamodule_id>
```

এতে সক্রিয় metamodule-এর ID যা-ই হোক, সেটি অ্যাক্সেস করার জন্য একটি স্থির path পাওয়া যায়।

**সুবিধা:**

- অ্যাক্সেসের path সবসময় একই থাকে
- সক্রিয় metamodule সহজে শনাক্ত করা যায়
- কনফিগারেশন সহজ হয়

### বাস্তব উদাহরণ: meta-overlayfs {#real-world-example-meta-overlayfs}

`meta-overlayfs` metamodule হলো অফিসিয়াল reference implementation। Metamodule ডেভেলপমেন্টের best practice-গুলো এতে দেখানো হয়েছে।

#### আর্কিটেকচার {#architecture}

`meta-overlayfs` একটি **dual-directory আর্কিটেকচার** ব্যবহার করে:

1. **Metadata ডিরেক্টরি**: `/data/adb/modules/`
   - এতে থাকে `module.prop`, `disable`, `skip_mount` marker
   - Boot-এর সময় দ্রুত স্ক্যান করা যায়
   - স্টোরেজ কম লাগে

2. **Content ডিরেক্টরি**: `/data/adb/metamodule/mnt/`
   - এতে থাকে মডিউলের আসল ফাইলগুলো (system, vendor, product ইত্যাদি)
   - একটি ext4 image-এ (`modules.img`) সংরক্ষিত
   - ext4-এর ফিচার কাজে লাগিয়ে জায়গার সাশ্রয়ী ব্যবহার

#### metamount.sh-এর বাস্তবায়ন {#metamount-sh-implementation}

`meta-overlayfs` যেভাবে mount handler বাস্তবায়ন করে:

```sh
#!/system/bin/sh
MODDIR="${0%/*}"
IMG_FILE="$MODDIR/modules.img"
MNT_DIR="$MODDIR/mnt"

# আগে থেকে মাউন্ট করা না থাকলে ext4 image মাউন্ট করা
if ! mountpoint -q "$MNT_DIR"; then
    mkdir -p "$MNT_DIR"
    mount -t ext4 -o loop,rw,noatime "$IMG_FILE" "$MNT_DIR"
fi

# Dual-directory সাপোর্টের জন্য এনভায়রনমেন্ট ভেরিয়েবল সেট করা
export MODULE_METADATA_DIR="/data/adb/modules"
export MODULE_CONTENT_DIR="$MNT_DIR"

# Mount binary চালানো
# (মাউন্টের আসল লজিক একটি Rust binary-তে আছে)
"$MODDIR/meta-overlayfs"
```

#### মূল ফিচার {#key-features}

**Overlayfs মাউন্টিং:**

- প্রকৃত systemless পরিবর্তনের জন্য kernel-এর overlayfs ব্যবহার করে
- একাধিক পার্টিশন সাপোর্ট করে (system, vendor, product, system_ext, odm, oem)
- `/data/adb/modules/.rw/`-এর মাধ্যমে read-write layer সাপোর্ট

**Source শনাক্তকরণ:**

```rust
// From meta-overlayfs/src/mount.rs
fsconfig_set_string(fs, "source", "KSU")?;  // REQUIRED!
```

এটি সব overlay mount-এর জন্য `dev=KSU` সেট করে, ফলে সেগুলো ঠিকভাবে শনাক্ত করা যায়।

### Best practice {#best-practices}

Metamodule তৈরি করার সময়:

1. Mount অপারেশনে **সবসময় source হিসেবে "KSU" সেট করুন** - kernel umount এবং zygisksu umount-এর ঠিকভাবে আনমাউন্ট করতে এটি লাগে
2. **Error সুন্দরভাবে সামলান** - boot প্রক্রিয়ায় সময় খুব গুরুত্বপূর্ণ
3. **স্ট্যান্ডার্ড flag-গুলো মেনে চলুন** - `skip_mount` ও `disable` সাপোর্ট করুন
4. **অপারেশনগুলো log করুন** - debug করার জন্য `echo` বা logging ব্যবহার করুন
5. **ভালোভাবে টেস্ট করুন** - মাউন্টের ত্রুটি bootloop ঘটাতে পারে
6. **আচরণ ডকুমেন্ট করুন** - আপনার metamodule কী করে তা স্পষ্টভাবে ব্যাখ্যা করুন
7. **Migration-এর পথ রাখুন** - অন্য সমাধান থেকে চলে আসতে ব্যবহারকারীদের সাহায্য করুন

### আপনার metamodule টেস্ট করা {#testing-your-metamodule}

রিলিজ করার আগে:

1. পরিষ্কার একটি KernelSU সেটআপে **ইনস্টলেশন টেস্ট করুন**
2. বিভিন্ন ধরনের মডিউল দিয়ে **মাউন্টিং যাচাই করুন**
3. প্রচলিত মডিউলগুলোর সাথে **সামঞ্জস্য দেখে নিন**
4. **আনইনস্টলেশন** ও cleanup **টেস্ট করুন**
5. **Boot performance যাচাই করুন** (metamount.sh কিন্তু blocking!)
6. Bootloop এড়াতে **error ঠিকভাবে সামলানো হচ্ছে তা নিশ্চিত করুন**

## সাধারণ জিজ্ঞাসা {#frequently-asked-questions}

### আমার কি metamodule লাগবে? {#do-i-need-a-metamodule}

**ব্যবহারকারীদের জন্য**: শুধু তখনই, যখন মাউন্ট দরকার হয় এমন মডিউল ব্যবহার করতে চান। আপনি যদি কেবল এমন মডিউল ব্যবহার করেন যেগুলো সিস্টেম ফাইল পরিবর্তন না করে শুধু script চালায়, তাহলে metamodule লাগবে না।

**মডিউল ডেভেলপারদের জন্য**: না, আপনি স্বাভাবিকভাবেই মডিউল তৈরি করবেন। আপনার মডিউলের মাউন্ট দরকার হলে তবেই ব্যবহারকারীর metamodule লাগবে।

**অ্যাডভান্সড ব্যবহারকারীদের জন্য**: শুধু তখনই, যখন মাউন্টের আচরণ কাস্টমাইজ করতে চান বা বিকল্প মাউন্ট বাস্তবায়ন তৈরি করতে চান।

### একাধিক metamodule রাখা যাবে কি? {#can-i-have-multiple-metamodules}

না। একসাথে কেবল একটি metamodule ইনস্টল করা যায়। এতে সংঘাত এড়ানো যায় এবং আচরণ অনুমানযোগ্য থাকে।

### আমার একমাত্র metamodule আনইনস্টল করলে কী হবে? {#what-happens-if-i-uninstall-my-only-metamodule}

মডিউলগুলো আর মাউন্ট হবে না। আপনার ডিভাইস স্বাভাবিকভাবেই boot হবে, তবে আরেকটি metamodule ইনস্টল না করা পর্যন্ত মডিউলের পরিবর্তনগুলো কার্যকর হবে না।

### meta-overlayfs কি বাধ্যতামূলক? {#is-meta-overlayfs-required}

না। এটি স্ট্যান্ডার্ড overlayfs মাউন্টিং দেয়, যা বেশিরভাগ মডিউলের সাথে সামঞ্জস্যপূর্ণ। ভিন্ন আচরণ দরকার হলে আপনি নিজের metamodule তৈরি করে নিতে পারেন।

## আরও দেখুন {#see-also}

- [মডিউল গাইড](module.md) - সাধারণ মডিউল ডেভেলপমেন্ট
- [Magisk-এর সাথে পার্থক্য](difference-with-magisk.md) - KernelSU ও Magisk-এর তুলনা
- [কীভাবে বিল্ড করবেন](how-to-build.md) - সোর্স থেকে KernelSU বিল্ড করা
