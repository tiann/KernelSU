---
description: One-shot script হলো মডিউলের মতো করে তৈরি ZIP ফাইল, যা KernelSU ম্যানেজার ইনস্টল না করে root shell-এ একবার চালায়। এখানে প্যাকেজের কাঠামো, params.json এবং প্রকাশ করার নিয়ম আলোচনা করা হয়েছে।
---

# One-shot script {#one-shot-scripts}

One-shot script হলো এমন একটি ZIP, যা KernelSU ম্যানেজার ইনস্টল না করে **একবার চালায়**। এটি মডিউলের মতোই প্যাকেজ করা হয়, কিন্তু ডিভাইসে কিছুই থেকে যায় না: ম্যানেজার ZIP-টি একটি প্রাইভেট ডিরেক্টরিতে extract করে, এতে ঘোষণা করা parameter-গুলো জানতে চায়, `action.sh`-এর সোর্স দেখায় এবং সেটি একটি root shell-এ চালায়। লুকানো কোনো সেটিং আনলক করা বা log এক্সপোর্ট করার মতো কাজে এটি ব্যবহার করুন; যা কিছু boot-এর সময় চলতে হবে বা সিস্টেম পার্টিশন পরিবর্তন করতে হবে, তা একটি [মডিউল](module.md) হওয়া উচিত।

## প্যাকেজের কাঠামো {#package-layout}

```txt
<id>-<version>.zip
├── module.prop      # the usual module.prop fields + oneshot=true
├── action.sh        # required: the script the manager runs
├── params.json      # optional: parameters asked before running
├── customize.sh     # optional: only used if the ZIP is installed as a module
└── other files      # data the script reads via $MODPATH
```

`module.prop`-এ [মডিউলের](module.md#module-prop) মতো একই ফিল্ড ব্যবহার করা হয়, সাথে যোগ হয় `oneshot`:

```txt
id=example_script
name=Example Script
version=v1
versionCode=1
author=Alice
description=Does a thing once
oneshot=true
```

`oneshot` পড়া হয় `metamodule`-এর মতো করেই: আশপাশের whitespace বাদ দিলে মানটি `1` অথবা `true` (ছোট-বড় হাতের অক্ষরে পার্থক্য করা হয় না) হতে হবে। অন্য যেকোনো মান থাকলে, অথবা `oneshot` লাইনটি না থাকলে, সেটি সাধারণ মডিউল হিসেবে গণ্য হবে।

`post-fs-data.sh`, `service.sh`, `system.prop`, `sepolicy.rule` বা `system/` ডিরেক্টরির মতো শুধু মডিউলে ব্যবহৃত ফাইল এতে রাখবেন না: one-shot রানে এগুলো কখনোই ব্যবহার করা হয় না। One-shot script কখনো metamodule হতে পারে না।

## Script চালানো {#running-a-script}

One-shot script চালানোর দুটি উপায় আছে:

- **মডিউল স্টোর থেকে**: [KernelSU Modules](https://modules.kernelsu.org) রেজিস্ট্রির যেসব এন্ট্রিতে `kind: script` আছে, সেগুলোতে একটি "Script" ব্যাজ দেখায় এবং **Install**-এর বদলে একটি **Run** বাটন থাকে। ডাউনলোড করা ফাইলটি রেজিস্ট্রিতে থাকা সাইজ ও SHA-256-এর সাথে মিলিয়ে দেখা হয়, এবং `module.prop`-এ অবশ্যই রেজিস্টার করা `id` থাকতে হবে।
- **লোকাল ZIP থেকে**: আপনি যদি স্টোরেজ থেকে একটিমাত্র ZIP বেছে নেন (বা অন্য কোনো অ্যাপ থেকে একটি খোলেন) এবং তার `module.prop`-এ `oneshot=true` থাকে, তাহলে ইনস্টলারের বদলে রান পেজ খোলে। এই পেজে **Install as module anyway** অপশনও থাকে।

চালানোর আগে ম্যানেজার যাচাই করে যে `module.prop`-এ একটি বৈধ `id`-সহ `oneshot` ঘোষণা করা আছে এবং ZIP-এর রুটে `action.sh` আছে, তারপর ZIP-টি extract করে। Absolute path, `..`, symlink এবং special file প্রত্যাখ্যান করা হয়, আর extract করা কনটেন্টের সীমা 64 MiB ও 4096টি এন্ট্রি।

রান পেজে parameter ফর্ম, `action.sh`-এর সোর্স এবং এই ডিভাইসে সর্বশেষ রানের তথ্য দেখানো হয়। নিশ্চিত করার পর ম্যানেজার global mount namespace-এ একটি নতুন root shell-এ script-টি চালায়, ঠিক মডিউলের Action বাটনের মতো:

```sh
cd <dir> && <env> /data/adb/ksu/bin/busybox sh ./action.sh </dev/null
```

আউটপুট Action-এর আউটপুটের মতোই দেখানো হয় এবং সেভ করা যায়। এরপর extract করা ডিরেক্টরিটি মুছে ফেলা হয়। ম্যানেজার শুধু সর্বশেষ রানটি (ভার্সন ও exit code) মনে রাখে; এখানে ইনস্টল থাকা অবস্থা বলে কিছু নেই এবং আপডেটও চেক করা হয় না।

### এনভায়রনমেন্ট ভেরিয়েবল {#environment-variables}

| ভেরিয়েবল | মান |
| --- | --- |
| `ASH_STANDALONE` | `1` |
| `KSU` | `true` |
| `KSU_VER`, `KSU_VER_CODE`, `KSU_KERNEL_VER_CODE` | KernelSU-এর ভার্সন, মডিউলের ক্ষেত্রে যেমন থাকে |
| `KSU_LATE_LOAD` | শুধু [late-load mode](module.md#late-load-mode)-এ `1` |
| `KSU_MODULE` | script-এর ID |
| `KSU_ONESHOT` | `1`; ইনস্টল করা মডিউলের Action বাটন থেকে one-shot রানকে আলাদা করে চেনার জন্য |
| `MODPATH` | extract করা ডিরেক্টরি; আপনার ডেটা ফাইলগুলো এখান থেকে পড়ুন |
| `PATH` | `$PATH:/data/adb/ksu/bin` |
| `KSU_PARAM_<KEY>` | প্রতিটি parameter-এর জন্য একটি করে, দেখুন [`params.json`](#params-json) |

Stdin হলো `/dev/null`, তাই script ইন্টারঅ্যাক্টিভভাবে ইনপুট পড়তে পারে না; এর বদলে parameter ঘোষণা করুন।

### Exit code {#exit-codes}

| Exit code | অর্থ |
| --- | --- |
| `0` | সফল। |
| `2` | এই ডিভাইসের জন্য প্রযোজ্য নয়; এটি ব্যর্থতা হিসেবে নয়, একটি নোটিশ হিসেবে দেখানো হয়। |
| অন্য যেকোনো মান | ব্যর্থ। |

## `params.json` {#params-json}

`params.json` ঐচ্ছিক। এটি ZIP-এর রুটে থাকে, UTF-8 JSON হতে হয় এবং এর আকার সর্বোচ্চ 64 KiB। ম্যানেজার এটি থেকে একটি ফর্ম তৈরি করে এবং প্রতিটি মান `KSU_PARAM_<KEY>` হিসেবে `action.sh`-এ পাঠায়।

```json
{
  "schemaVersion": 1,
  "params": [
    {
      "key": "ENABLE_FASTBOOT",
      "type": "bool",
      "label": "Also enable fastboot",
      "description": "Optional longer help text",
      "default": true
    },
    { "key": "MODE", "type": "enum", "label": "Mode", "default": "a",
      "options": [ { "value": "a", "label": "A" }, { "value": "b" } ] },
    { "key": "NAME", "type": "string", "label": "Name", "default": "", "maxLength": 64,
      "required": false },
    { "key": "COUNT", "type": "int", "label": "Count", "default": 1, "min": 0, "max": 10 }
  ]
}
```

| ফিল্ড | নিয়ম |
| --- | --- |
| `schemaVersion` | অবশ্যই `1` হতে হবে। |
| `params` | সর্বোচ্চ 16টি parameter। |
| `key` | `^[A-Z][A-Z0-9_]{0,31}$`, অনন্য (unique) হতে হবে। মানটি script-এ পৌঁছায় `KSU_PARAM_<key>` হিসেবে। |
| `type` | `bool`, `enum`, `string` অথবা `int`। |
| `label` | আবশ্যক, 1–200 অক্ষর। Label যেভাবে লেখা হয়েছে সেভাবেই দেখানো হয় (একটিমাত্র ভাষায়)। |
| `description` | ঐচ্ছিক, `label`-এর মতো একই নিয়ম। |

টাইপ অনুযায়ী:

| টাইপ | ফিল্ড | যেভাবে পাঠানো হয় |
| --- | --- | --- |
| `bool` | `default`: `true` / `false` (ডিফল্ট `false`)। | `true` / `false` |
| `enum` | `options`: 1–32টি এন্ট্রি `{value, label?}`; `value`-কে `^[A-Za-z0-9._-]{1,64}$`-এর সাথে মিলতে হবে এবং অনন্য হতে হবে। `default` অবশ্যই মানগুলোর কোনো একটি হতে হবে (ডিফল্ট: প্রথম অপশন)। | অপশনের মান |
| `string` | `default` (ডিফল্ট `""`), `maxLength` 1–1024 (ডিফল্ট 256), `required` (ডিফল্ট `false`; আবশ্যক না হলে ফাঁকা মান চলবে)। মানে NUL বা line break থাকতে পারবে না। | যেভাবে লেখা হয়েছে |
| `int` | ঐচ্ছিক `min` / `max` এবং `default` (ডিফল্ট `min`, আর `min` না থাকলে `0`); 32-bit signed integer। | দশমিক (decimal) |

প্রতিটি parameter-এর `default`-কে তার নিজের শর্তগুলো পূরণ করতে হবে। `params.json` অবৈধ হলে ম্যানেজার script-টি চালাতে অস্বীকার করে।

::: warning
`string` মানের ফরম্যাট যাচাই করা হয় না। প্রতিটি মান single quote-এর মধ্যে পাঠানো হয়, তাই যে shell `action.sh` চালু করে সে কখনোই এটি expand করে না; তবু `action.sh`-কে অবশ্যই মানটি যাচাই করতে হবে এবং ব্যবহারের সময় quote করতে হবে।
:::

## উদাহরণ {#example}

```sh
#!/system/bin/sh
# action.sh
MODPATH=${MODPATH:-${0%/*}}

if [ "$(getprop ro.miui.ui.version.name)" = "" ]; then
  echo "Not a MIUI device"
  exit 2
fi

echo "Mode: ${KSU_PARAM_MODE:-a}"
if [ "$KSU_PARAM_ENABLE_FASTBOOT" = "true" ]; then
  sh "$MODPATH/fastboot.sh" || exit 1
fi
echo "Done"
```

## পুরোনো ম্যানেজারের সাথে সামঞ্জস্য {#compatibility-with-older-managers}

যেসব ম্যানেজারে one-shot সাপোর্ট নেই, সেগুলো ZIP-টিকে একটি সাধারণ মডিউল হিসেবে ইনস্টল করে, যার Action বাটন `action.sh` চালায়। সে ক্ষেত্রেও `action.sh` যেন কাজ করে তা নিশ্চিত করুন: সেখানে `KSU_ONESHOT`, `MODPATH` ও `KSU_PARAM_*` সেট করা থাকে না, এবং working directory হয় মডিউলের ডিরেক্টরি। ওপরের উদাহরণের মতো ডিফল্ট মানে fallback করুন:

```sh
MODPATH=${MODPATH:-${0%/*}}
MODE=${KSU_PARAM_MODE:-a}
```

## প্রকাশ করা {#publishing}

[KernelSU Modules](https://modules.kernelsu.org)-এ কোনো one-shot script প্রকাশ করতে `module.yaml`-এ `kind: script` সেট করুন। রেজিস্ট্রির নিয়মগুলোর জন্য [Script entries](https://github.com/KernelSU-Modules/tools/blob/main/docs/developers/module-yaml.md#script-entries-kind-script) দেখুন।
