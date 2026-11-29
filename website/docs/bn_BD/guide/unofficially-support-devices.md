---
description: KernelSU সাপোর্টসহ কমিউনিটির রক্ষণাবেক্ষণ করা non-GKI kernel সোর্সের আর্কাইভ করা তালিকা। KernelSU ডেভেলপাররা এগুলো পর্যালোচনা করেননি; নিজ দায়িত্বে ব্যবহার করুন।
---

# আনঅফিসিয়ালি সাপোর্টেড ডিভাইস {#unofficially-supported-devices}

::: warning
এই ডকুমেন্টটি শুধু আর্কাইভ হিসেবে রেফারেন্সের জন্য রাখা হয়েছে এবং এটি আর রক্ষণাবেক্ষণ করা হয় না।
KernelSU v1.0 থেকে আমরা non-GKI ডিভাইসের অফিসিয়াল সাপোর্ট বন্ধ করে দিয়েছি।
:::

::: warning
এই পেজে non-GKI ডিভাইসের জন্য KernelSU সাপোর্ট করে এমন kernel-গুলোর তালিকা আছে, যেগুলো অন্য ডেভেলপাররা রক্ষণাবেক্ষণ করেন।
:::

::: warning
এই পেজের উদ্দেশ্য শুধু আপনার ডিভাইসের জন্য প্রযোজ্য সোর্স কোড খুঁজে পেতে সাহায্য করা। এর মানে এই **নয়** যে KernelSU ডেভেলপাররা সেই সোর্স কোড পর্যালোচনা করেছেন। এগুলো আপনাকে নিজ দায়িত্বে ব্যবহার করতে হবে।
:::

<script setup>
import data from '../../repos.json'
</script>

<table>
   <thead>
      <tr>
         <th>মেইনটেইনার</th>
         <th>রিপোজিটরি</th>
         <th>সাপোর্টেড ডিভাইস</th>
      </tr>
   </thead>
   <tbody>
    <tr v-for="repo in data" :key="repo.devices">
        <td><a :href="repo.maintainer_link" target="_blank" rel="noreferrer">{{ repo.maintainer }}</a></td>
        <td><a :href="repo.kernel_link" target="_blank" rel="noreferrer">{{ repo.kernel_name }}</a></td>
        <td>{{ repo.devices }}</td>
    </tr>
   </tbody>
</table>
