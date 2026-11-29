---
description: KernelSU सपोर्ट वाले, कम्युनिटी द्वारा मेंटेन किए गए non-GKI kernel सोर्स की आर्काइव की गई सूची। KernelSU डेवलपर ने इनकी समीक्षा नहीं की है; इस्तेमाल अपने जोखिम पर करें।
---

# अनौपचारिक रूप से सपोर्टेड डिवाइस {#unofficially-supported-devices}

::: warning
यह डॉक्यूमेंट सिर्फ़ आर्काइव के तौर पर संदर्भ के लिए रखा गया है और अब इसे मेंटेन नहीं किया जाता।
KernelSU v1.0 से हमने non-GKI डिवाइस का आधिकारिक सपोर्ट बंद कर दिया है।
:::

::: warning
इस पेज पर non-GKI डिवाइस के लिए KernelSU को सपोर्ट करने वाले वे kernel दिए गए हैं जिन्हें दूसरे डेवलपर मेंटेन करते हैं।
:::

::: warning
इस पेज का मकसद सिर्फ़ आपके डिवाइस से जुड़ा सोर्स कोड ढूँढने में आपकी मदद करना है। इसका यह मतलब **नहीं** है कि KernelSU डेवलपर ने उस सोर्स कोड की समीक्षा की है। आपको इसे अपने जोखिम पर इस्तेमाल करना चाहिए।
:::

<script setup>
import data from '../../repos.json'
</script>

<table>
   <thead>
      <tr>
         <th>मेंटेनर</th>
         <th>रिपॉज़िटरी</th>
         <th>सपोर्टेड डिवाइस</th>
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
