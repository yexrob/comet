// The windows of a computer that runs Comet, one by itself at a time. Its
// screen is made up (COMET_DEMO_PAIR: what its code says). A code is good for
// one phone, so each of these tests has a run of its own.
import { expect, test } from "nsh/test";
import { paired } from "./paired";

test("one window shows by itself, and another one after it", async () => {
  const { app, enter } = await paired();
  await enter();
  for (const window of ["To the harbour", "Old town", "Inbox"]) expect(app.shows(`label:${window}`)).toBe(true);
  // Applications with a window are not said twice, and rare ones not at once.
  expect(app.shows("label:Music")).toBe(true);
  expect(app.shows("label:Maps")).toBe(false);
  expect(app.shows("label:Weather")).toBe(false);
  await app.press("全部");
  await app.waitFor("label:Weather");
  await app.press("label:To the harbour");
  await app.waitFor("label:打开别的窗口", { timeout: 15000 });
  await app.wait(1500);
  await app.screenshot(".nsh/shots/window-dark.png");
  expect(app.shows("label:触控板模式")).toBe(false);
  // By its title, without a way over the page before.
  await app.press("label:切换窗口");
  await app.chooseMenuItem("Old town");
  await app.waitFor("Old town");
  await app.wait(900);
  // Both are in the dock now.
  await app.press("label:To the harbour");
  await app.waitFor("To the harbour");
  await app.wait(900);
  await app.drag("label:电脑屏幕", { x: 0, y: -160 });
  await app.drag("label:电脑屏幕", { x: 0, y: 0 });
  await app.wait(600);
  await app.press("label:打开别的窗口");
  await app.waitFor("打开的窗口");
  await app.wait(1200);
  await app.screenshot(".nsh/shots/choose-again-dark.png");
  expect(app.shows("label:电脑屏幕")).toBe(false);
});

test("menus, a new window and a closed one", async () => {
  const { app, enter } = await paired();
  await enter();
  await app.press("label:Inbox");
  await app.waitFor("label:打开别的窗口", { timeout: 15000 });
  await app.wait(1500);
  await app.press("label:更多");
  await app.chooseMenuItem("Letters的菜单栏 > File > New");
  // The computer goes on to the new window, and so does the phone.
  await app.waitFor("Untitled", { timeout: 8000 });
  await app.wait(900);
  await app.press("label:更多");
  await app.chooseMenuItem("和电脑上一样");
  await app.wait(900);
  await app.press("label:更多");
  await app.chooseMenuItem("关闭这个窗口");
  await app.wait(1500);
  expect(app.shows("Untitled")).toBe(false);
});

test("an application opens, and is looked at", async () => {
  const { app, enter } = await paired();
  await enter();
  await app.press("label:Music");
  await app.waitFor("label:打开别的窗口", { timeout: 15000 });
  await app.waitFor("Music");
  await app.wait(900);
  await app.press("label:返回");
  await app.waitFor("打开的窗口");
  await app.wait(1200);
  // What is not there is said, and return opens the first that is.
  await app.type("label:搜索窗口和应用", "zebra");
  await app.waitFor("没有找到“zebra”");
  await app.press("label:清空搜索");
  await app.type("label:搜索窗口和应用", "old");
  await app.wait(500);
  expect(app.shows("label:Old town")).toBe(true);
  expect(app.shows("label:Inbox")).toBe(false);
  expect(app.shows("label:整个桌面")).toBe(false);
  await app.submit("label:搜索窗口和应用");
  await app.waitFor("label:打开别的窗口", { timeout: 15000 });
  await app.waitFor("Old town");
});

test("a locked computer says so, and comes back", async () => {
  const { app, enter } = await paired();
  await enter();
  await app.press("label:Inbox");
  await app.waitFor("label:打开别的窗口", { timeout: 15000 });
  await app.wait(1500);
  await app.press("label:键盘");
  await app.type("label:远程键盘输入", "q");
  await app.waitFor("电脑锁屏了", { timeout: 5000 });
  await app.screenshot(".nsh/shots/window-locked-dark.png");
  await app.waitFor("电脑锁屏了", { timeout: 8000, state: "gone" });
  await app.waitFor("label:打开别的窗口", { timeout: 5000 });
});

test("recording that gives no picture is said, and started anew", async () => {
  const { app, enter } = await paired();
  await enter();
  await app.press("label:Inbox");
  await app.waitFor("label:打开别的窗口", { timeout: 15000 });
  await app.wait(1500);
  await app.press("label:键盘");
  await app.type("label:远程键盘输入", "b");
  // It tries once more by itself.
  await app.waitFor("电脑的录屏服务卡住了", { timeout: 15000 });
  await app.screenshot(".nsh/shots/window-stuck-dark.png");
  await app.press("重启录屏服务");
  await app.waitFor("电脑的录屏服务卡住了", { timeout: 5000, state: "gone" });
  await app.wait(6000);
  expect(app.shows("电脑的录屏服务卡住了")).toBe(false);
  expect(app.shows("正在打开屏幕")).toBe(false);
});

test("the phone is a display of the computer", async () => {
  const { app, enter } = await paired();
  await enter();
  await app.press("label:铺满手机");
  await app.waitFor("label:打开应用", { timeout: 15000 });
  await app.wait(1500);
  await app.screenshot(".nsh/shots/full-dark.png");
  expect(app.shows("label:触控板模式")).toBe(false);
  // The strip has all windows. One that is touched comes to the front, and
  // its menu bar with it.
  for (const window of ["To the harbour", "Old town", "Inbox"]) expect(app.shows(`label:${window}`)).toBe(true);
  await app.press("label:Inbox");
  await app.wait(900);
  await app.press("label:更多");
  await app.chooseMenuItem("Letters的菜单栏 > File > New");
  await app.waitFor("label:Untitled", { timeout: 8000 });
  await app.press("label:打开应用");
  await app.chooseMenuItem("Music");
  await app.waitFor("label:Music", { timeout: 8000 });
  await app.wait(900);
  await app.press("label:更多");
  await app.chooseMenuItem("内容多一些");
  await app.wait(900);
  await app.screenshot(".nsh/shots/full-more-dark.png");
  await app.press("label:更多");
  await app.chooseMenuItem("控制键");
  await app.waitFor("label:Command");
  await app.wait(700);
  await app.screenshot(".nsh/shots/full-keys-dark.png");
  await app.press("label:返回");
  await app.waitFor("打开的窗口");
  await app.wait(1200);
  expect(app.shows("label:电脑屏幕")).toBe(false);
});

test("a phone that is a display waits for a locked computer", async () => {
  const { app, enter } = await paired();
  await enter();
  await app.press("label:铺满手机");
  await app.waitFor("label:打开应用", { timeout: 15000 });
  await app.wait(1500);
  await app.press("label:键盘");
  await app.type("label:远程键盘输入", "q");
  await app.waitFor("电脑锁屏了", { timeout: 5000 });
  // The strip is gone, and there is still a way out.
  expect(app.shows("label:打开应用")).toBe(false);
  expect(app.shows("label:返回")).toBe(true);
  await app.waitFor("电脑锁屏了", { timeout: 8000, state: "gone" });
  await app.waitFor("label:打开应用", { timeout: 8000 });
});
