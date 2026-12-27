// Pairs with a computer that runs Comet, and looks at its made-up screen
// (COMET_DEMO_PAIR: what its code says). A code is good for one phone, so each
// of these tests has a run of its own.
import { expect, test } from "nsh/test";
import { open } from "./open";
import { paired } from "./paired";

test("scans, and gets terminals and the screen", async () => {
  const colorScheme = "light";
  const app = await open("..", { network: "live", colorScheme });
  const shot = (name: string) => app.screenshot(`.nsh/shots/${name}-${colorScheme}.png`);
  await app.waitFor("添加电脑", { timeout: 20000 });
  await app.wait(500);
  await app.press("添加电脑");
  await app.waitFor("扫码配对");
  await app.wait(700);
  await shot("pair");
  await app.press("扫码配对");
  await app.wait(1600);
  await shot("pair-done");
  await app.press("完成");
  await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
  await app.wait(700);
  await shot("pair-home");
  await app.press("label:电脑菜单");
  await app.chooseMenuItem("远程桌面");
  await app.waitFor("打开的窗口", { timeout: 15000 });
  await app.wait(1200);
  await shot("choose");
  await app.press("label:整个桌面");
  await app.waitFor("label:触控板模式", { timeout: 15000 });
  await app.wait(2000);
  await shot("film");
  await app.drag("label:电脑屏幕", { x: 60, y: 40 });
  await app.press("label:更多");
  await app.chooseMenuItem("内建显示器");
  await app.wait(900);
  await app.press("label:缩放");
  await app.wait(900);
  await shot("film-near");
  expect(app.shows("label:电脑屏幕")).toBe(true);
});

test("the screen can be left, and be ended from there", async () => {
  const { app, whole } = await paired();
  await whole();
  await app.press("label:返回");
  await app.waitFor("打开的窗口");
  await app.wait(900);
  expect(app.shows("label:电脑屏幕")).toBe(false);
  await app.press("label:结束控制");
  await app.wait(900);
  expect(app.shows("打开的窗口")).toBe(false);
  await whole();
  // Whoever sits there ends it: it does not come back by itself.
  await app.press("label:键盘");
  await app.type("label:远程键盘输入", "e");
  await app.waitFor("电脑那边结束了控制", { timeout: 5000 });
  await app.wait(1500);
  await app.screenshot(".nsh/shots/film-ended-dark.png");
  expect(app.shows("电脑那边结束了控制")).toBe(true);
  await app.press("重新连接");
  await app.waitFor("label:触控板模式", { timeout: 15000 });
  await app.press("label:返回");
  await app.waitFor("打开的窗口");
  await app.wait(900);
  expect(app.shows("label:电脑屏幕")).toBe(false);
  await app.press("label:结束控制");
  await app.wait(900);
  expect(app.shows("打开的窗口")).toBe(false);
});

// These keys make that whole computer stand still, for three seconds and for
// ten: by then the connection is given up, and there is another one.
for (const [cut, key] of [
  ["a cut", "z"],
  ["a long cut", "y"],
]) {
  test(`${cut} is told, and what is typed meanwhile is not lost`, async () => {
    const { app, whole } = await paired();
    await whole();
    await app.press("label:键盘");
    await app.type("label:远程键盘输入", key);
    await app.waitFor("画面停住了", { timeout: 10000 });
    await app.type("label:远程键盘输入", "e");
    await app.waitFor("连上后送出");
    // Where the cursor is by now that computer cannot say: the person does.
    await app.waitFor("点一下输入框再送出", { timeout: 30000 });
    expect(app.shows("画面停住了")).toBe(false);
    await app.press("label:发送");
    await app.waitFor("电脑那边结束了控制", { timeout: 5000 });
  }, 90000);
}

test("by hand where there is no Comet", async () => {
  const app = await open("..", { network: "live", colorScheme: "dark" });
  await app.waitFor("添加电脑", { timeout: 20000 });
  await app.wait(500);
  await app.screenshot(".nsh/shots/pair-none-dark.png");
  await app.press("添加电脑");
  await app.waitFor("扫码配对");
  await app.wait(700);
  await app.screenshot(".nsh/shots/pair-dark.png");
  await app.press("没有装 Comet？用 SSH 连接");
  await app.waitFor("label:用户名");
  await app.wait(700);
  await app.screenshot(".nsh/shots/pair-by-hand-dark.png");
});
