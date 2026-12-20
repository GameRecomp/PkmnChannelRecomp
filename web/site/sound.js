// SPDX-License-Identifier: MIT
// The game's sound: asks its worker for samples ahead of time, and plays them.

const PIECE = 1024; /* pairs of samples */
const AHEAD = 4; /* pieces: 85 ms */

class GameSound extends AudioWorkletProcessor {
  constructor() {
    super();
    this.pieces = [];
    this.at = 0;
    this.asked = 0;
    this.port.onmessage = ({ data }) => {
      this.source = data;
      this.source.onmessage = (m) => {
        this.asked -= 1;
        this.pieces.push(m.data);
      };
    };
  }

  process(_, [[left, right]]) {
    if (!this.source) return true;
    for (let k = 0; k < left.length; k += 1) {
      const piece = this.pieces[0];
      if (!piece) break; /* silence */
      left[k] = piece[this.at];
      if (right) right[k] = piece[this.at + 1];
      this.at += 2;
      if (this.at >= piece.length) {
        this.pieces.shift();
        this.at = 0;
      }
    }
    while (this.pieces.length + this.asked < AHEAD) {
      this.asked += 1;
      this.source.postMessage(PIECE * 2);
    }
    return true;
  }
}
registerProcessor('game-sound', GameSound);
