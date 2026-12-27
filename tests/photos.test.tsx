// Pictures: in a conversation, sent from the phone, and in a terminal.
import { expect, test } from "nsh/test";
import { open } from "./open";

const SHOT = new URL("./files/shot.png", import.meta.url);

for (const colorScheme of ["light", "dark"] as const) {
  const start = async (more = {}) => {
    const app = await open("..", { network: "live", colorScheme, ...more });
    await app.waitFor("核对", { timeout: 20000 });
    await app.wait(500);
    await app.press("核对");
    await app.press("一致，继续");
    await app.waitFor("按钮改高", { timeout: 20000 });
    await app.wait(500);
    return { app, shot: (name: string) => app.screenshot(`.nsh/shots/${name}-${colorScheme}.png`) };
  };

  test(`a conversation has pictures, ${colorScheme}`, async () => {
    const { app, shot } = await start();
    await app.press("按钮改高");
    await app.waitFor("label:看图片", { timeout: 20000 });
    await app.wait(1800);
    await shot("photos");
    // The mark an agent leaves for one is not shown.
    expect(app.texts().join("\n")).not.toContain("[Image");
    expect(app.count("label:看图片")).toBeGreaterThan(2);
    // The first lies under the title.
    await app.press("label:看图片 >> nth=1");
    await app.wait(2500);
    await shot("photo-open");
  });

  test(`pictures are sent, ${colorScheme}`, async () => {
    const { app, shot } = await start();
    await app.press("示例");
    await app.waitFor("发给 示例 Agent", { timeout: 20000 });
    await app.press("label:添加 >> nth=0");
    await app.chooseMenuItem("照片");
    await app.wait(1500);
    await shot("photos-picked");
    await app.waitFor("label:去掉这张图片", { timeout: 10000 });
    await app.press("label:添加 >> nth=0");
    await app.chooseMenuItem("文件");
    await app.waitFor("label:去掉这个文件", { timeout: 10000 });
    await app.wait(900);
    await app.type("label:发消息", "照这个改");
    await shot("photos-waiting");
    await app.press("label:去掉这张图片 >> nth=0");
    await app.press("label:发送");
    await app.waitFor("允许一次", { timeout: 10000 });
    await app.wait(900);
    await shot("photos-sent");
    expect(app.texts()).toContain("照这个改");
    expect(app.texts()).toContain("报价单.pdf");
    // The agent may repeat what it was given; the person's own words do not.
    expect(app.texts().filter((t: string) => !t.startsWith("收到")).join("\n")).not.toContain("comet.");
    await app.press("允许一次");
    await app.wait(2500);
  });

  test(`pictures are pasted, ${colorScheme}`, async () => {
    const { app, shot } = await start();
    await app.press("示例");
    await app.waitFor("发给 示例 Agent", { timeout: 20000 });
    // Words go in as ever, also with a picture of them, as cells of a table are copied.
    await app.paste("label:发消息", { text: "一\t二", files: [SHOT.pathname] });
    await app.wait(300);
    expect(app.value("label:发消息")).toBe("一\t二");
    expect(app.count("label:去掉这张图片") + app.count("label:取消上传")).toBe(0);
    await app.clear("label:发消息");

    // A picture shows at once, and is not left behind by a quick return.
    await app.paste("label:发消息", { files: [SHOT.pathname] });
    await app.type("label:发消息", "看这张");
    await app.waitFor("label:取消上传");
    await shot("paste-going");
    await app.press("label:发送");
    expect(app.value("label:发消息")).toBe("看这张");
    await app.waitFor("label:去掉这张图片", { timeout: 10000 });
    // One copied where files are kept, with its name; and a folder, which is none.
    await app.paste("label:发消息", { text: "shot.png", uris: [SHOT.href, new URL("./files", import.meta.url).href] });
    await app.waitUntil(() => app.count("label:去掉这张图片") === 2, { timeout: 10000 });
    expect(app.texts()).toContain("文件夹和读不了的文件没有带上");
    expect(app.value("label:发消息")).toBe("看这张");
    // One that did not get there stays, holds the message back, and goes again.
    await app.paste("label:发消息", { files: [new URL("./files/lost.png", import.meta.url).pathname] });
    await app.waitFor("label:重新上传", { timeout: 10000 });
    await shot("paste-there");
    await app.press("label:发送");
    expect(app.value("label:发消息")).toBe("看这张");
    await app.press("label:重新上传");
    await app.waitUntil(() => app.count("label:去掉这张图片") === 3, { timeout: 10000 });
    await app.press("label:去掉这张图片 >> nth=2");
    await app.press("label:去掉这张图片 >> nth=1");
    await app.press("label:发送");
    await app.waitFor("允许一次", { timeout: 10000 });
    await app.waitFor("label:看图片", { timeout: 10000 });
    expect(app.texts()).toContain("看这张");
    expect(app.count("label:去掉这张图片")).toBe(0);
    await app.press("允许一次");
    await app.wait(1500);
  });

  test(`a picture is copied, ${colorScheme}`, async () => {
    const { app } = await start({ clipboard: "x" });
    await app.press("按钮改高");
    await app.waitFor("label:看图片", { timeout: 20000 });
    await app.wait(1500);
    expect(app.clipboard()).toBe("x");
    await app.rightClick("label:看图片 >> nth=0");
    await app.chooseMenuItem("复制图片");
    await app.waitFor("已复制图片", { timeout: 10000 });
    // A picture took the place of the words.
    expect(app.clipboard()).toBe(null);
  });

  test(`a picture is copied from where it is looked at, ${colorScheme}`, async () => {
    const { app } = await start({ clipboard: "x" });
    await app.press("按钮改高");
    await app.waitFor("label:看图片", { timeout: 20000 });
    await app.wait(1500);
    // The first lies under the title.
    await app.press("label:看图片 >> nth=1");
    await app.waitFor("label:产物菜单", { timeout: 10000 });
    await app.press("label:产物菜单");
    await app.chooseMenuItem("复制图片");
    await app.waitFor("已复制图片", { timeout: 10000 });
    expect(app.clipboard()).toBe(null);
  });
}
