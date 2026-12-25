// What an agent made comes over the page, and can stay above it or as a
// window of its own.
import { expect, test } from "nsh/test";
import { open } from "./open";

for (const colorScheme of ["light", "dark"] as const) {
  test(`over the page and above it, ${colorScheme}`, async () => {
    const app = await open("..", { network: "live", colorScheme });
    const shot = (name: string) => app.screenshot(`.nsh/shots/pop-${name}-${colorScheme}.png`);
    await app.waitFor("核对", { timeout: 20000 });
    await app.wait(500);
    await app.press("核对");
    await app.press("一致，继续");
    await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
    await app.wait(700);
    await app.press("给结账页加上 Apple Pay");
    await app.waitFor("支持的设备会显示 Apple Pay，其他设备仍走银行卡表单。", { timeout: 20000 });
    await app.wait(600);
    const show = async () => {
      await app.press("label:更多");
      await app.chooseMenuItem("全部产物");
      await app.waitFor("网页");
      await app.wait(500);
      await app.press("checkout-report.html >> nth=0");
      await app.waitFor("label:独立窗口");
      await app.wait(1500);
    };
    await show();
    await shot("over");
    expect(app.shows("label:第 2 个分屏，产物")).toBe(false);
    // Swiped down it stays: that is the page's own. Its header takes it away.
    await app.drag("id:artifact", { x: 0, y: 400 });
    await app.wait(700);
    expect(app.shows("label:独立窗口")).toBe(true);
    await app.drag("id:artifact header", { x: 0, y: 60 });
    await app.wait(700);
    expect(app.shows("label:独立窗口")).toBe(true);
    await app.drag("id:artifact header", { x: 0, y: 400 });
    await app.wait(700);
    expect(app.shows("label:独立窗口")).toBe(false);

    await show();
    await app.press("label:关闭产物");
    await app.wait(700);
    expect(app.shows("label:独立窗口")).toBe(false);

    await show();
    await app.press("label:上下分屏");
    await app.waitFor("label:拖动分屏");
    await app.wait(1500);
    await shot("half");
    expect(app.shows("label:独立窗口")).toBe(false);
    await app.press("label:看终端");
    await app.wait(1200);
    await shot("half-terminal");
    await app.press("label:终端画面");
    await app.wait(900);
    await shot("half-typing");
    await app.press("label:收起键盘");
    await app.wait(700);
    await app.drag("label:拖动分屏", { x: 0, y: 130 });
    await app.wait(900);
    await shot("half-dragged");

    await app.press("label:产物菜单");
    await app.chooseMenuItem("独立窗口");
    await app.waitFor("label:第 2 个分屏，产物");
    await app.wait(1000);
    await shot("window");
    expect(app.shows("label:拖动分屏")).toBe(false);
    await app.press("label:更多");
    await app.chooseMenuItem("上下分屏");
    await app.waitFor("label:拖动分屏");
    await app.wait(900);
    // Pushed up all the way, it goes.
    await app.drag("label:拖动分屏", { x: 0, y: -420 });
    await app.wait(900);
    expect(app.shows("label:拖动分屏")).toBe(false);
    await shot("alone");
    await app.press("撤销");
    await app.waitFor("label:拖动分屏");
  }, 60000);
}
