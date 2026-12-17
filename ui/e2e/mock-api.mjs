// Tiruan Messages API: giliran pertama memanggil add_scene (dan scene_from_image
// bila ada lampiran), giliran berikutnya menutup dengan teks.
import { createServer } from 'node:http';

let n = 0;
createServer((req, res) => {
  let raw = '';
  req.on('data', (c) => (raw += c));
  req.on('end', () => {
    n += 1;
    const body = JSON.parse(raw);
    const last = body.messages.at(-1).content;
    let out;
    if (last.some((b) => b.type === 'tool_result')) {
      out = { stop_reason: 'end_turn', content: [{ type: 'text', text: 'Cincin emas ditambahkan. Pertunjukan tetap aman.' }] };
    } else {
      const content = [
        { type: 'thinking', thinking: '', signature: 'mock' },
        { type: 'tool_use', id: `t${n}`, name: 'add_scene', input: { scene: { name: 'Cincin emas', shape: { type: 'ring' } }, position: 1 } },
      ];
      if (last.some((b) => b.type === 'image')) {
        content.push({ type: 'tool_use', id: `i${n}`, name: 'scene_from_image', input: { attachment: 0, name: 'Dari lampiran' } });
      }
      out = { stop_reason: 'tool_use', content };
    }
    const data = JSON.stringify({ id: `m${n}`, type: 'message', role: 'assistant', model: body.model, usage: {}, ...out });
    res.writeHead(200, { 'content-type': 'application/json' }).end(data);
  });
}).listen(Number(process.argv[2]), '127.0.0.1');
