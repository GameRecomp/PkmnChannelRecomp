// SPDX-License-Identifier: MIT
// A worker that copies the player's image to where the next visit finds it, while the page goes on.
import { keepDisc } from './kept.js';

onmessage = async ({ data }) => {
  let told = 0;
  try {
    await keepDisc(data.file, (part) => {
      if (performance.now() - told < 100) return;
      told = performance.now();
      postMessage({ part });
    });
    postMessage({ kept: true });
  } catch (e) {
    postMessage({ failed: `${e?.message || e}` });
  }
};
