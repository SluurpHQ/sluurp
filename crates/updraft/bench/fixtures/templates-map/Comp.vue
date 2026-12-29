<template>
  <div :class="{ 'bg-green-100': isActive, 'text-red-600': hasError }" class="p-3 md:p-5">{{ msg }}</div>
</template>
<script setup>
const cls = ["text-left", isBig ? "text-2xl" : "text-sm"]
</script>
<style scoped>.x { @apply mt-1 }</style>
