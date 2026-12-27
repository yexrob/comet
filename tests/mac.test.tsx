// The client in a Mac's window (COMET_MAC_CLIENT), against a computer that
// runs Comet's own host (its link in .nsh/link.ts: `export const link = "comet://…"`).
// A link is good once, so one test runs at a time.
import { expect, test } from "nsh/test";
import { open } from "./open";
import { link } from "../.nsh/link";

const start = (colorScheme: "light" | "dark") =>
  open("..", { network: "live", colorScheme, width: 1120, height: 740, clipboard: link });

for (const colorScheme of ["light", "dark"] as const) {
test(`looks ${colorScheme}`, async () => {
  const app = await start(colorScheme);
  const shot = (name: string) => app.screenshot(`.nsh/shots/mac-${name}-${colorScheme}.png`);
  await app.waitFor("添加电脑", { timeout: 20000 });
  await app.wait(500);
  await shot("empty");
  await app.press("添加电脑");
  await app.waitFor("粘贴配对链接");
  await app.wait(700);
  await shot("add");
  await app.press("粘贴配对链接");
  await app.waitFor("配对这台电脑？");
  await app.wait(500);
  await shot("meant");
  await app.press("配对");
  await app.waitFor("完成", { timeout: 15000 });
  await app.wait(700);
  await shot("paired");
  await app.press("完成");
  await app.waitFor("换按钮样式", { timeout: 20000 });
  await app.wait(900);
  await shot("home");
  // The search field stays inside the list at the side.
  await app.press("label:搜索");
  await app.wait(700);
  await app.type("label:搜索会话", "按钮");
  await app.wait(400);
  await shot("search");
  const field = app.layout("label:搜索会话")!;
  expect(field.x).toBeGreaterThanOrEqual(16);
  expect(field.x + field.width).toBeLessThanOrEqual(300);
  await app.press("label:关闭搜索");
  await app.wait(600);
  await app.press("label:设置");
  await app.wait(900);
  await shot("settings");
  await app.keyboard.press("escape");
  await app.wait(600);
  await app.press("换按钮样式");
  await app.waitFor("label:发消息", { timeout: 20000 });
  await app.wait(900);
  await shot("chat");
}, 60000);
}

test("keys and the mouse", async () => {
  const app = await start("dark");
  const shot = (name: string) => app.screenshot(`.nsh/shots/mac-${name}-dark.png`);
  await app.waitFor("添加电脑", { timeout: 20000 });
  await app.press("添加电脑");
  await app.press("粘贴配对链接");
  await app.waitFor("配对这台电脑？");
  await app.wait(400);
  await app.press("配对");
  await app.waitFor("完成", { timeout: 15000 });
  await app.press("完成");
  await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
  await app.wait(600);
  await app.press("给结账页加上 Apple Pay");
  await app.waitFor("label:看终端", { timeout: 20000 });
  await app.press("label:看终端");
  await app.wait(1000);
  // One takes the place of the other: the list never goes.
  expect(app.shows("换按钮样式")).toBe(true);
  // The demo's program shows what it gets: ^[ for Esc, ^[[A for up.
  await app.type("label:终端输入", "ls ");
  // A click takes the keyboard from the field; it has to come back.
  await app.press("label:终端画面");
  await app.wait(300);
  await app.keyboard.press("up");
  await app.keyboard.press("escape");
  await app.wait(700);
  await shot("terminal");
  await app.press("label:电脑菜单");
  await app.chooseMenuItem("远程桌面");
  await app.waitFor("打开的窗口", { timeout: 15000 });
  await app.wait(1200);
  await shot("choose");
  await app.press("label:Old town");
  await app.waitFor("label:切换窗口", { timeout: 15000 });
  await app.wait(1500);
  await shot("window");
  await app.press("label:返回");
  await app.wait(900);
  await app.press("label:整个桌面");
  await app.waitFor("label:电脑屏幕", { timeout: 15000 });
  await app.wait(1500);
  await shot("screen");
  await app.drag("label:电脑屏幕", { x: 0, y: 0 });
  await app.drag("label:电脑屏幕", { x: 60, y: 40 });
  await app.wait(200);
  await app.keyboard.press("cmd+c");
  await app.type("label:远程键盘输入", "Hi");
  await app.wait(400);
});
