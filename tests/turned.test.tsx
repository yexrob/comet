// The phone on its side: nothing lies under the notch.
import { expect, test } from "nsh/test";
import { open } from "./open";

const lying = { width: 844, height: 390, safeArea: { top: 0, left: 59, right: 59, bottom: 21 } };

const start = async () => {
  const app = await open("..", { network: "live", colorScheme: "light", ...lying });
  await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.screenshot(".nsh/shots/turned-home.png");
  await app.press("核对");
  await app.wait(500);
  await app.screenshot(".nsh/shots/turned-trust.png");
  await app.press("一致，继续");
  await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
  await app.wait(700);
  return app;
};

test("panes, lying", async () => {
  const app = await start();
  const shot = (name: string) => app.screenshot(`.nsh/shots/turned-${name}.png`);
  await app.press("给结账页加上 Apple Pay");
  await app.waitFor("checkout-report.html", { timeout: 20000 });
  await app.wait(600);
  await shot("chat");
  await app.press("label:看终端");
  await app.wait(700);
  await shot("terminal");
  await app.press("label:更多");
  await app.chooseMenuItem("全部产物");
  await app.waitFor("网页");
  await app.wait(500);
  await shot("files");
  await app.press("checkout-report.html");
  await app.waitFor("label:独立窗口");
  await app.wait(700);
  await shot("pop");
  await app.press("label:独立窗口");
  await app.waitFor("label:第 2 个分屏，产物");
  await app.wait(1200);
  await shot("window");
  await app.press("label:窗口总览");
  await app.wait(900);
  await shot("spread");
  await app.press("全部标签");
  await app.wait(900);
  await shot("tabs");
  await app.press("label:关闭总览");
  await app.wait(900);
  // Stood up, the window in front is still the one in front.
  await app.setViewport(390, 844);
  await app.wait(700);
  await shot("stood");
});

test("settings and the computer's screen, lying", async () => {
  const app = await start();
  const shot = (name: string) => app.screenshot(`.nsh/shots/turned-${name}.png`);
  await app.press("label:设置");
  await app.wait(700);
  await app.press("键盘");
  await app.wait(700);
  await shot("settings");
  await app.press("label:关闭");
  await app.wait(700);
  await app.press("label:电脑菜单");
  await app.chooseMenuItem("远程桌面");
  await app.waitFor("登录这台电脑的屏幕");
  await app.wait(600);
  await shot("sign");
  await app.type("label:登录密码", "demo");
  await app.press("打开屏幕");
  await app.waitFor("label:触控板模式", { timeout: 15000 });
  await app.wait(900);
  await shot("desk");
  await app.press("label:控制键");
  await app.wait(700);
  await shot("keys");
  expect(app.texts()).toContain("esc");
});
