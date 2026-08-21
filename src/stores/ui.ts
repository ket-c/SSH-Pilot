import { defineStore } from 'pinia';
import { ref } from 'vue';

export const useUiStore = defineStore('ui', () => {
  const searchQuery = ref('');
  const helpOpen = ref(false);
  return { searchQuery, helpOpen };
});
