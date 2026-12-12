---
description: App Profile root অ্যাপের uid, gid, groups, capabilities ও SELinux rule সীমিত করে, এবং non-root অ্যাপের জন্য মডিউল আনমাউন্ট করা হবে কি না তা নিয়ন্ত্রণ করে।
---

# App Profile {#app-profile}

App Profile হলো বিভিন্ন অ্যাপের কনফিগারেশন কাস্টমাইজ করার জন্য KernelSU-এর দেওয়া একটি মেকানিজম।

যেসব অ্যাপকে root permission দেওয়া হয়েছে (অর্থাৎ যারা `su` ব্যবহার করতে পারে), তাদের ক্ষেত্রে App Profile-কে Root Profile-ও বলা যায়। এটি দিয়ে `su` কমান্ডের `uid`, `gid`, `groups`, `capabilities` এবং `SELinux` rule কাস্টমাইজ করা যায়, আর এভাবে root ব্যবহারকারীর ক্ষমতা সীমিত করা যায়। যেমন, firewall অ্যাপকে ফাইল অ্যাক্সেসের permission না দিয়ে শুধু নেটওয়ার্ক permission দেওয়া যায়, অথবা freeze অ্যাপকে পূর্ণ root অ্যাক্সেসের বদলে shell permission দেওয়া যায়: **ন্যূনতম ক্ষমতার নীতি (principle of least privilege) মেনে ক্ষমতাকে গণ্ডির মধ্যে রাখা।**

Root permission নেই এমন সাধারণ অ্যাপের ক্ষেত্রে App Profile নিয়ন্ত্রণ করতে পারে kernel ও মডিউল সিস্টেম এই অ্যাপগুলোর সাথে কেমন আচরণ করবে। যেমন, মডিউলের কারণে হওয়া পরিবর্তনগুলোর ব্যাপারে কোনো ব্যবস্থা নেওয়া হবে কি না, তা এটি ঠিক করে দিতে পারে। এই কনফিগারেশনের ভিত্তিতে kernel ও মডিউল সিস্টেম সিদ্ধান্ত নিতে পারে, যেমন "লুকানো"-র (hiding) মতো অপারেশন চালানো।

## Root Profile {#root-profile}

### UID, GID ও Groups {#uid-gid-and-groups}

Linux সিস্টেমে দুটি ধারণা আছে: user ও group। প্রত্যেক user-এর একটি user ID (UID) থাকে, এবং একজন user একাধিক group-এর সদস্য হতে পারে, যার প্রতিটির নিজস্ব group ID (GID) আছে। এই ID-গুলো দিয়ে সিস্টেমে user-দের শনাক্ত করা হয় এবং তারা কোন কোন সিস্টেম রিসোর্স অ্যাক্সেস করতে পারবে তা নির্ধারণ করা হয়।

যে user-এর UID 0, তাকে root user বলা হয়, আর যে group-এর GID 0, তাকে root group বলা হয়। সাধারণত root user group-এর হাতেই সিস্টেমের সর্বোচ্চ ক্ষমতা থাকে।

Android সিস্টেমে প্রতিটি অ্যাপ একটি আলাদা user হিসেবে কাজ করে (shared UID-এর ক্ষেত্র ছাড়া), যার একটি স্বতন্ত্র UID থাকে। যেমন, `0` মানে root user, `1000` মানে `system`, `2000` মানে ADB shell, আর `10000` থেকে `19999` পর্যন্ত UID-গুলো সাধারণ অ্যাপের।

::: info
এখানে যে UID-এর কথা বলা হচ্ছে, তা Android সিস্টেমের multiple users বা work profile-এর ধারণা থেকে আলাদা। Work profile আসলে UID-এর পরিসরকে ভাগ করে বাস্তবায়ন করা হয়। যেমন, 10000-19999 হলো মূল user-এর, আর 110000-119999 হলো একটি work profile-এর। এদের মধ্যে প্রতিটি সাধারণ অ্যাপের নিজস্ব স্বতন্ত্র UID থাকে।
:::

প্রতিটি অ্যাপের একাধিক group থাকতে পারে; এর মধ্যে GID হলো primary group, যা সাধারণত UID-এর সাথে মিলে যায়। বাকি group-গুলোকে বলা হয় supplementary group। কিছু permission group-এর মাধ্যমে নিয়ন্ত্রিত হয়, যেমন নেটওয়ার্ক অ্যাক্সেস বা Bluetooth অ্যাক্সেসের permission।

উদাহরণস্বরূপ, ADB shell-এ `id` কমান্ড চালালে আউটপুট এ রকম দেখাতে পারে:

```sh
oriole:/ $ id
uid=2000(shell) gid=2000(shell) groups=2000(shell),1004(input),1007(log),1011(adb),1015(sdcard_rw),1028(sdcard_r),1078(ext_data_rw),1079(ext_obb_rw),3001(net_bt_admin),3002(net_bt),3003(inet),3006(net_bw_stats),3009(readproc),3011(uhid),3012(readtracefs) context=u:r:shell:s0
```

এখানে UID হলো `2000`, এবং GID (primary group ID)-ও `2000`। এ ছাড়া এটি কয়েকটি supplementary group-এর সদস্য, যেমন `inet` (যার মানে `AF_INET` ও `AF_INET6` socket তৈরি করতে পারা) এবং `sdcard_rw` (যার মানে SD কার্ডে read/write permission থাকা)।

KernelSU-এর Root Profile দিয়ে `su` চালানোর পরের root প্রসেসের UID, GID ও groups কাস্টমাইজ করা যায়। যেমন, কোনো root অ্যাপের Root Profile-এ তার UID `2000` সেট করা যায়, যার মানে `su` ব্যবহার করলে অ্যাপটির প্রকৃত permission হবে ADB shell-এর সমান। পাশাপাশি `inet` group সরিয়ে দেওয়া যায়, যাতে `su` কমান্ড নেটওয়ার্ক অ্যাক্সেস করতে না পারে।

::: tip দ্রষ্টব্য
App Profile শুধু `su` ব্যবহারের পরের root প্রসেসের permission নিয়ন্ত্রণ করে, অ্যাপের নিজের permission নিয়ন্ত্রণ করে না। কোনো অ্যাপ যদি নেটওয়ার্ক অ্যাক্সেসের permission চেয়ে নিয়ে থাকে, তাহলে `su` ব্যবহার না করেও সে নেটওয়ার্ক অ্যাক্সেস করতে পারবে। `su` থেকে `inet` group সরালে শুধু `su`-এর নেটওয়ার্ক অ্যাক্সেসই বন্ধ হয়।
:::

Root Profile kernel-এর ভেতরেই কার্যকর (enforce) করা হয় এবং এটি root অ্যাপের স্বেচ্ছামূলক আচরণের ওপর নির্ভর করে না, যা `su`-এর মাধ্যমে user বা group বদলানোর ক্ষেত্রে হয়ে থাকে। `su` permission দেওয়ার বিষয়টি পুরোপুরি ব্যবহারকারীর নিয়ন্ত্রণে থাকে, ডেভেলপারের নয়।

### Capabilities {#capabilities}

Capabilities হলো Linux-এ ক্ষমতা (privilege) আলাদা করে ভাগ করার একটি মেকানিজম।

Permission যাচাইয়ের ক্ষেত্রে প্রচলিত `UNIX` ইমপ্লিমেন্টেশনগুলো প্রসেসকে দুই শ্রেণিতে ভাগ করে: privileged প্রসেস (যাদের effective user ID `0`, যাকে superuser বা root বলা হয়) এবং unprivileged প্রসেস (যাদের effective UID শূন্য নয়)। Privileged প্রসেস kernel-এর সব permission যাচাই এড়িয়ে যায়, আর unprivileged প্রসেসকে তার credentials-এর (সাধারণত: effective UID, effective GID এবং supplementary group-এর তালিকা) ভিত্তিতে পূর্ণাঙ্গ permission যাচাইয়ের মধ্য দিয়ে যেতে হয়।

Linux 2.2 থেকে, প্রথাগতভাবে superuser-এর সাথে যুক্ত ক্ষমতাগুলোকে Linux আলাদা আলাদা এককে ভাগ করেছে, যেগুলোকে capabilities বলা হয় এবং যেগুলো স্বতন্ত্রভাবে চালু বা বন্ধ করা যায়।

প্রতিটি capability এক বা একাধিক ক্ষমতার প্রতিনিধিত্ব করে। যেমন, `CAP_DAC_READ_SEARCH` বোঝায় ফাইল পড়ার permission যাচাই এবং ডিরেক্টরির read ও execute permission যাচাই এড়িয়ে যাওয়ার ক্ষমতা। Effective UID `0` (root user) হওয়া সত্ত্বেও কোনো user-এর যদি `CAP_DAC_READ_SEARCH` বা তার চেয়ে উঁচু কোনো capability না থাকে, তার মানে root হয়েও সে ইচ্ছেমতো ফাইল পড়তে পারবে না।

KernelSU-এর Root Profile দিয়ে `su` চালানোর পরের root প্রসেসের capabilities কাস্টমাইজ করা যায়, ফলে আংশিক "root ক্ষমতা" দেওয়া সম্ভব হয়। ওপরে বলা UID ও GID-এর ব্যাপারটি থেকে ভিন্নভাবে, কিছু root অ্যাপের `su` ব্যবহারের পর UID `0`-ই প্রয়োজন হয়। এমন ক্ষেত্রে UID `0`-এর এই root user-এর capabilities সীমিত করে দিলে সে কী কী অপারেশন চালাতে পারবে তা নিয়ন্ত্রণ করা যায়।

::: tip জোরালো পরামর্শ
Linux-এর capability-সংক্রান্ত [অফিসিয়াল ডকুমেন্টেশনে](https://man7.org/linux/man-pages/man7/capabilities.7.html) প্রতিটি capability কোন ক্ষমতা বোঝায় তার বিস্তারিত ব্যাখ্যা আছে। Capabilities কাস্টমাইজ করতে চাইলে আগে এই ডকুমেন্টটি পড়ে নেওয়ার জন্য জোরালোভাবে পরামর্শ দেওয়া হচ্ছে।
:::

### SELinux {#selinux}

SELinux একটি শক্তিশালী Mandatory Access Control (MAC) মেকানিজম। এটি **default deny** নীতিতে চলে: যে কাজের স্পষ্ট অনুমতি দেওয়া নেই, তা প্রত্যাখ্যান করা হয়।

SELinux দুটি global মোডে চলতে পারে:

1. Permissive মোড: প্রত্যাখ্যানের (denial) ঘটনাগুলো log করা হয়, কিন্তু কার্যকর করা হয় না।
2. Enforcing মোড: প্রত্যাখ্যানের ঘটনাগুলো log করা হয় এবং কার্যকরও করা হয়।

::: warning
আধুনিক Android সিস্টেম সামগ্রিক নিরাপত্তা নিশ্চিত করতে SELinux-এর ওপর ব্যাপকভাবে নির্ভর করে। "Permissive মোডে" চলে এমন কোনো কাস্টম সিস্টেম ব্যবহার না করার জন্য জোরালো পরামর্শ দেওয়া হচ্ছে, কারণ পুরোপুরি উন্মুক্ত একটি সিস্টেমের তুলনায় তাতে উল্লেখযোগ্য কোনো বাড়তি সুবিধা নেই।
:::

SELinux-এর পুরো ধারণা ব্যাখ্যা করা জটিল এবং এই ডকুমেন্টের পরিধির বাইরে। নিচের রিসোর্সগুলো থেকে আগে এটি কীভাবে কাজ করে তা বুঝে নেওয়ার পরামর্শ দেওয়া হচ্ছে:

1. [Wikipedia](https://en.wikipedia.org/wiki/Security-Enhanced_Linux)
2. [Red Hat: What Is SELinux?](https://www.redhat.com/en/topics/linux/what-is-selinux)
3. [ArchLinux: SELinux](https://wiki.archlinux.org/title/SELinux)

KernelSU-এর Root Profile দিয়ে `su` চালানোর পরের root প্রসেসের SELinux context কাস্টমাইজ করা যায়। এই context-এর জন্য নির্দিষ্ট access control rule ঠিক করে দেওয়া যায়, ফলে root permission-এর ওপর সূক্ষ্ম (fine-grained) নিয়ন্ত্রণ পাওয়া যায়।

সাধারণ ক্ষেত্রে কোনো অ্যাপ `su` চালালে প্রসেসটি **অবাধ অ্যাক্সেস** থাকা একটি SELinux domain-এ চলে যায়, যেমন `u:r:ksu:s0`। Root Profile-এর মাধ্যমে এই domain-কে বদলে একটি কাস্টম domain করা যায়, যেমন `u:r:app1:s0`, এবং এই domain-এর জন্য একগুচ্ছ rule নির্ধারণ করা যায়:

```sh
type app1
enforce app1
typeattribute app1 mlstrustedsubject
allow app1 * * *
```

মনে রাখবেন, `allow app1 * * *` rule-টি শুধু দেখানোর উদ্দেশ্যে ব্যবহার করা হয়েছে। বাস্তবে এই rule ব্যাপকভাবে ব্যবহার করা উচিত নয়, কারণ Permissive মোডের সাথে এর খুব একটা পার্থক্য নেই।

### Escalation {#escalation}

Root Profile-এর কনফিগারেশন ঠিকভাবে সেট করা না হলে escalation (ক্ষমতা বেড়ে যাওয়া)-এর পরিস্থিতি তৈরি হতে পারে। তখন Root Profile-এর আরোপ করা সীমাবদ্ধতাগুলো অনিচ্ছাকৃতভাবে অকার্যকর হয়ে যেতে পারে।

যেমন, আপনি যদি ADB shell user-কে root permission দেন (যা বেশ প্রচলিত), তারপর কোনো সাধারণ অ্যাপকে root permission দিয়ে তার Root Profile-এ UID 2000 (যা ADB shell user-এর UID) কনফিগার করেন, তাহলে অ্যাপটি `su` কমান্ড দুবার চালিয়ে পূর্ণ root অ্যাক্সেস পেয়ে যেতে পারে:

1. প্রথমবার `su` চালালে তা App Profile-এর অধীনে থাকবে এবং `0` (root)-এর বদলে UID `2000` (ADB shell)-এ চলে যাবে।
2. দ্বিতীয়বার `su` চালালে, যেহেতু UID এখন `2000` এবং কনফিগারেশনে UID `2000` (ADB shell)-কে root অ্যাক্সেস দেওয়া আছে, তাই অ্যাপটি পূর্ণ root ক্ষমতা পেয়ে যাবে।

:::tip টিপ
আপনার কাস্টম `App Profile`-এ `NO_NEW_PRIVS` flag চালু করতে পারেন।
এতে প্রসেসটি `su` কমান্ডের মাধ্যমে আবার বেরিয়ে গিয়ে ক্ষমতা বাড়িয়ে নিতে পারে না।

তবে এই flag **শুধু** KernelSU-কে ওই প্রসেসের ক্ষমতা বাড়ানো থেকে বিরত রাখে; Linux-এর অন্যান্য মেকানিজম ব্যবহার করে সে তখনও বেরিয়ে যেতে পারে।

তাই permission সেটিংসের ব্যাপারে অনুগ্রহ করে খুব সতর্ক থাকুন।
:::

## Non-root profile {#non-root-profile}

### Umount modules {#umount-modules}

সিস্টেম পার্টিশন পরিবর্তন করার জন্য KernelSU একটি systemless মেকানিজম দেয়, যা OverlayFS মাউন্ট করার মাধ্যমে বাস্তবায়িত। তবে কিছু অ্যাপ এই আচরণের প্রতি সংবেদনশীল হতে পারে। সে ক্ষেত্রে "Umount modules" অপশন সেট করে এসব অ্যাপের জন্য মাউন্ট হওয়া মডিউলগুলো আনমাউন্ট করে দেওয়া যায়।

এ ছাড়া KernelSU ম্যানেজারের সেটিংস ইন্টারফেসে "Umount modules by default" অপশন আছে। ডিফল্টভাবে এই অপশন **চালু** থাকে, যার মানে বাড়তি কোনো সেটিং প্রয়োগ না করলে KernelSU বা কিছু মডিউল এই অ্যাপের জন্য মডিউলগুলো আনমাউন্ট করে দেবে। এই সেটিং আপনার পছন্দ না হলে, অথবা এটি নির্দিষ্ট কিছু অ্যাপে প্রভাব ফেললে, আপনার সামনে নিচের বিকল্পগুলো আছে:

1. "Umount modules by default" অপশন চালু রাখুন, আর যেসব অ্যাপে মডিউল লোড হওয়া দরকার, সেগুলোর App Profile-এ আলাদাভাবে "Umount modules" অপশন বন্ধ করে দিন ("whitelist"-এর মতো কাজ করে)।
2. "Umount modules by default" অপশন বন্ধ রাখুন, আর যেসব অ্যাপে মডিউল লোড হওয়া দরকার, সেগুলোর App Profile-এ আলাদাভাবে "Umount modules" অপশন চালু করে দিন ("blacklist"-এর মতো কাজ করে)।

::: info
Kernel ভার্সন 5.10 বা তার পরের ডিভাইসে kernel বাড়তি কিছু করা ছাড়াই মডিউলগুলো আনমাউন্ট করে দেয়। তবে 5.10-এর নিচের kernel ভার্সনের ডিভাইসে এই অপশন নিছক একটি কনফিগারেশন সেটিং, এবং KernelSU নিজে কোনো ব্যবস্থা নেয় না। 5.10-এর আগের kernel ভার্সনে "Umount modules" অপশন ব্যবহার করতে চাইলে `fs/namespace.c`-তে `path_umount` ফাংশনটি backport করতে হবে। এ বিষয়ে আরও তথ্য পাবেন [non-GKI ডিভাইসে ইন্টিগ্রেট করা](https://kernelsu.org/guide/how-to-integrate-for-non-gki.html#how-to-backport-path_umount) পেজের শেষে। Zygisksu-র মতো কিছু মডিউলও মডিউল আনমাউন্ট করা প্রয়োজন কি না তা ঠিক করতে এই অপশন ব্যবহার করতে পারে।
:::
