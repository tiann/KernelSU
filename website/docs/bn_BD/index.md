---
layout: home
title: হোম

hero:
  name: KernelSU
  text: Android-এর জন্য kernel-ভিত্তিক root সমাধান
  tagline: ""
  image:
    src: /logo.png
    alt: KernelSU
  actions:
    - theme: brand
      text: শুরু করুন
      link: /bn_BD/guide/what-is-kernelsu
    - theme: alt
      text: GitHub-এ দেখুন
      link: https://github.com/tiann/KernelSU

features:
  - title: Kernel-ভিত্তিক
    details: নাম থেকেই বোঝা যায়, KernelSU চলে Linux kernel-এর ভেতরে, ফলে userspace অ্যাপগুলোর ওপর এর নিয়ন্ত্রণ অনেক বেশি।
  - title: Root access নিয়ন্ত্রণ
    details: শুধু অনুমতি পাওয়া অ্যাপগুলোই su ব্যবহার করতে বা দেখতে পারে; বাকি সব অ্যাপ এর অস্তিত্ব টেরই পায় না।
  - title: কাস্টমাইজযোগ্য root privilege
    details: KernelSU-তে su-এর uid, gid, groups, capabilities এবং SELinux rule কাস্টমাইজ করা যায়, ফলে root privilege আরও সুরক্ষিত ও সীমিত রাখা সম্ভব।
  - title: Metamodule ব্যবস্থা
    details: Pluggable মডিউল অবকাঠামোর মাধ্যমে systemless উপায়ে /system পরিবর্তন করা যায়। মডিউল মাউন্ট চালু করতে meta-overlayfs-এর মতো একটি metamodule ইনস্টল করুন।
