// The audio side. It owns one instance of the engine and never waits.
class VoicePlayer extends AudioWorkletProcessor {
  constructor({ processorOptions }) {
    super();
    const module = new WebAssembly.Module(processorOptions.wasm);
    this.x = new WebAssembly.Instance(module, {}).exports;
    this.player = 0;
    this.touches = [];
    this.count = 0;
    this.port.onmessage = ({ data }) => this.receive(data);
  }

  floats(data) {
    // Making room can move the memory, so look at it afterwards.
    const at = this.x.reserve(data.length * 4);
    new Float32Array(this.x.memory.buffer, at, data.length).set(data);
    return data.length;
  }

  receive([what, ...args]) {
    const { x } = this;
    if (what === "person") {
      if (this.player) x.player_close(this.player);
      this.player = x.player_new(this.floats(args[0]));
      this.touches.forEach((value, i) => x.player_touch(this.player, i, value));
      return;
    }
    if (what === "record") {
      this.recording = args[0];
      return;
    }
    if (what === "touch") this.touches[args[0]] = args[1];
    if (!this.player) return;
    if (what === "line") x.player_load(this.player, this.floats(args[0]));
    else x["player_" + what](this.player, ...args);
  }

  process([input], [output]) {
    const { x, player } = this;
    if (!player) return true;
    if (input[0]) x.player_hear(player, this.floats(input[0]));
    const from = x.player_render(player, output[0].length);
    const audio = new Float32Array(x.memory.buffer, from, output[0].length);
    for (const channel of output) channel.set(audio);
    if (this.recording) this.port.postMessage(["audio", audio.slice()]);
    if (++this.count % 4 === 0) {
      this.port.postMessage([
        x.player_beat(player), x.player_progress(player), x.player_tongue(player, false),
        x.player_tongue(player, true), x.player_presence(player), x.player_voiced(player),
      ]);
    }
    return true;
  }
}
registerProcessor("voice-player", VoicePlayer);
