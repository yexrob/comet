// A conversation is read once: it can be waited for or not, and is still
// there after its page was left. COMET_DEMO_SLOW makes the first reading slow.
import { expect, test } from "nsh/test";
import { open } from "./open";

test("a conversation stays", async () => {
  const app = await open("..", { network: "live", colorScheme: "light" });
  const shot = (name: string) => app.screenshot(`.nsh/shots/${name}.png`);
  await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
  await app.press("一致，继续");
  await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
  await app.wait(700);
  await app.press("给结账页加上 Apple Pay");
  await app.waitFor("正在读取对话…");
  await app.wait(700);
  await shot("chat-loading");
  await app.wait(400);
  await shot("chat-loading-2");
  await app.press("取消，看终端");
  await app.wait(600);
  await shot("chat-cancelled");
  // Cancelled is cancelled: it does not come by itself.
  await app.wait(3000);
  expect(app.texts()).not.toContain("页面在 http://localhost:5173/");
  await app.press("label:看聊天");
  await app.waitFor("正在读取对话…");
  await app.waitFor("label:发消息", { timeout: 10000 });
  await app.wait(700);
  await app.press("改了 3 个文件，运行了 2 条命令");
  await app.type("label:发消息", "还没发");
  await app.wait(500);
  await shot("chat-left");
  await app.press("label:返回");
  await app.wait(900);
  await app.press("给结账页加上 Apple Pay");
  await app.wait(250);
  // Well before it could have been read again.
  expect(app.texts()).not.toContain("正在读取对话…");
  expect(app.texts()).toContain("支持的设备会显示 Apple Pay，其他设备仍走银行卡表单。");
  await app.wait(700);
  await shot("chat-back");
  // The same from the middle.
  await app.scroll("改了 3 个文件，运行了 2 条命令", -180);
  await app.wait(500);
  await shot("chat-middle");
  await app.press("label:看终端");
  await app.wait(700);
  await app.press("label:看聊天");
  await app.wait(900);
  await shot("chat-middle-back");
  // Still there: from the end it could not go on by as much.
  await app.scroll("改了 3 个文件，运行了 2 条命令", 180);
}, 60000);

test("a conversation is on its way, dark", async () => {
  const app = await open("..", { network: "live", colorScheme: "dark" });
  await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
  await app.press("一致，继续");
  await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
  await app.wait(700);
  await app.press("给结账页加上 Apple Pay");
  await app.waitFor("正在读取对话…");
  await app.wait(900);
  await app.screenshot(".nsh/shots/chat-loading-dark.png");
});
