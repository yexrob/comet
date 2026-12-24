// Once connected, all is there: a conversation is read before it is opened,
// and a terminal shows what it showed when it is opened again.
import { expect, test } from "nsh/test";
import { open } from "./open";

test("the way in, and from one session to another", async () => {
  const app = await open("..", { network: "live", colorScheme: "light" });
  const shot = (name: string) => app.screenshot(`.nsh/shots/${name}.png`);
  await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
  await app.press("一致，继续");
  await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
  // Read ahead, all of them, one after the other.
  await app.wait(4000);
  await app.press("给结账页加上 Apple Pay");
  await app.wait(250);
  expect(app.texts()).not.toContain("正在读取对话…");
  expect(app.texts()).toContain("支持的设备会显示 Apple Pay，其他设备仍走银行卡表单。");
  await app.wait(500);
  await app.press("label:返回");
  await app.wait(700);
  await app.press("按钮改高");
  await app.wait(250);
  expect(app.texts()).not.toContain("正在读取对话…");
  expect(app.count("label:看图片")).toBeGreaterThan(0);
  await app.wait(500);
  await app.press("label:返回");
  await app.wait(700);
  await app.press("bash >> nth=0");
  await app.wait(1800);
  await shot("kept-first");
  await app.press("label:返回");
  await app.wait(700);
  await app.press("bash >> nth=0");
  await app.wait(120);
  expect(app.texts()).not.toContain("正在打开终端");
  await shot("kept-again");
}, 60000);
