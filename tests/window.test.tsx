// What an agent made, open as windows of its tab.
import { expect, test } from "nsh/test";
import { open } from "./open";

// While one pane slides to the next, both have the button.
const more = async (app: Awaited<ReturnType<typeof open>>, item: string) => {
  for (let left = 20; ; left--) {
    try {
      await app.press("label:更多");
      break;
    } catch (e) {
      if (!left || !String(e).includes("matches 2")) throw e;
      await app.wait(200);
    }
  }
  await app.chooseMenuItem(item);
};

for (const colorScheme of ["light", "dark"] as const) {
test(`windows beside the terminal, ${colorScheme}`, async () => {
  const app = await open("..", { network: "live", colorScheme });
  const shot = (name: string) => app.screenshot(`.nsh/shots/${name}-${colorScheme}.png`);
  await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
  await app.press("一致，继续");
  await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
  await app.wait(700);
  await app.press("给结账页加上 Apple Pay");
  await app.waitFor("支持的设备会显示 Apple Pay，其他设备仍走银行卡表单。", { timeout: 20000 });
  await app.wait(600);
  await more(app, "全部产物");
  await app.waitFor("网页");
  await app.wait(500);
  await app.press("checkout-report.html >> nth=0");
  // It comes over the page first, and stays when that is asked for.
  await app.waitFor("label:独立窗口");
  await app.wait(700);
  await app.press("label:独立窗口");
  await app.waitFor("label:第 2 个分屏，产物");
  await app.wait(150);
  await shot("window");
  await app.wait(1500);
  await shot("artifact");
  expect(app.texts()).toContain("checkout-report.html");
  // A finger on it is the page's own, and goes to no other window. Where the
  // track has slid to is not known here: the line is of the pane beside it.
  const line = "改了 3 个文件，运行了 2 条命令";
  await app.drag(line, { x: 330, y: 0 });
  await app.wait(700);
  expect(app.shows("label:批注")).toBe(true);
  await app.press("label:第 1 个分屏");
  await app.wait(700);
  expect(app.shows("label:批注")).toBe(false);
  await app.drag(line, { x: -330, y: 0 });
  await app.wait(900);
  expect(app.shows("label:批注")).toBe(true);
  await more(app, "电脑宽度");
  await app.wait(600);
  await shot("desk-wide");
  await app.press("label:第 1 个分屏");
  await app.wait(700);
  await more(app, "全部产物");
  await app.waitFor("网页");
  await app.wait(500);
  await shot("files");
  expect(app.texts()).toContain("网页");
  // Another one is one more window; closed, the one before it is in front.
  await app.press("ApplePayButton.tsx");
  await app.waitFor("label:独立窗口");
  await app.wait(700);
  await app.press("label:独立窗口");
  await app.waitFor("label:第 3 个分屏，产物");
  await app.wait(1200);
  await shot("window-two");
  await app.press("label:窗口总览");
  await app.wait(140);
  await shot("spread-mid");
  await app.wait(900);
  await shot("spread");
  await app.press("label:窗口：checkout-report.html");
  await app.wait(120);
  await shot("spread-back");
  await app.wait(900);
  await shot("spread-done");
  await app.press("label:第 3 个分屏，产物");
  await app.wait(600);
  await more(app, "关闭产物");
  await app.wait(700);
  await shot("window-shut");
  expect(app.texts()).toContain("checkout-report.html");
}, 60000);
}
