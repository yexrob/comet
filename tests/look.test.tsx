// The app against a computer made for the test (COMET_DEMO: address, port,
// user and key file). Pictures go to .nsh/shots.
import { expect, test } from "nsh/test";
import { open } from "./open";

for (const colorScheme of ["light", "dark"] as const) {
test(`a conversation, its terminal and what it made, ${colorScheme}`, async () => {
  const app = await open("..", { network: "live", colorScheme });
  const shot = (name: string) => app.screenshot(`.nsh/shots/${name}-${colorScheme}.png`);
  await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
  await app.press("一致，继续");
  await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
  await app.wait(700);
  await app.press("给结账页加上 Apple Pay");
  await app.waitFor("label:发消息", { timeout: 20000 });
  await app.wait(700);
  await shot("chat");
  await app.press("改了 3 个文件，运行了 2 条命令");
  await app.wait(400);
  await shot("steps");
  await app.press("label:看终端");
  await app.wait(900);
  await shot("terminal");
  await app.press("label:看聊天");
  await app.waitFor("label:发消息");
  await app.type("label:发消息", "圆角用 12");
  await app.press("label:发送");
  await app.press("label:看终端");
  await app.wait(900);
  await shot("typed");
  await app.press("label:终端画面");
  await app.wait(800);
  await shot("bar");
  // The demo's program shows what it gets: ^[ for Esc, ^[[A for up.
  await app.press("label:Control 键");
  await app.press("label:Control 键");
  await app.type("label:终端输入", "v");
  await app.press("label:Control 键");
  await app.press("label:Esc 键");
  await app.drag("label:方向键，按住往一边拖", { x: 0, y: -20 });
  await app.wait(700);
  await shot("keys");
  await app.press("label:写消息");
  await app.wait(700);
  await shot("write");
  await app.press("label:收起键盘");
  await app.press("label:看聊天");
  await app.wait(1200);
  await shot("cards");
});
}
