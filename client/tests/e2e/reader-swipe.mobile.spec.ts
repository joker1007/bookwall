import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { test, expect } from "./helpers/test-base";

const FIXTURES_PATH = fileURLToPath(
  new URL("../../../server/spec/fixtures/files", import.meta.url),
);

test.skip(({ hasTouch }) => !hasTouch, "swipe paging needs a touch device");

// Pinned by file: the fixtures also hold a vertical (RTL) EPUB, and the list
// order is not stable, so picking "the first epub" flips swipe direction.
async function bookIdFor(page: Page, fileName: string) {
  const libRes = await page.request.post("/api/libraries", {
    data: { name: "Swipe Fixtures", path: FIXTURES_PATH },
  });
  expect(libRes.ok()).toBeTruthy();
  const lib = (await libRes.json()) as { id: number };
  const scanRes = await page.request.post(`/api/libraries/${lib.id}/scans`);
  expect(scanRes.status()).toBe(202);
  const listRes = await page.request.get(`/api/books?library_id=${lib.id}`);
  const { books } = (await listRes.json()) as {
    books: { id: number; file_path: string }[];
  };
  const book = books.find((b) => b.file_path.split("/").pop() === fileName);
  expect(book, `fixtures should contain ${fileName}`).toBeTruthy();
  return book!.id;
}

async function swipe(page: Page, fromX: number, toX: number, y = 400) {
  const cdp = await page.context().newCDPSession(page);
  const steps = 5;
  await cdp.send("Input.dispatchTouchEvent", {
    type: "touchStart",
    touchPoints: [{ x: fromX, y }],
  });
  for (let i = 1; i <= steps; i++) {
    await cdp.send("Input.dispatchTouchEvent", {
      type: "touchMove",
      touchPoints: [{ x: fromX + ((toX - fromX) * i) / steps, y }],
    });
  }
  await cdp.send("Input.dispatchTouchEvent", {
    type: "touchEnd",
    touchPoints: [],
  });
  await cdp.detach();
}

const header = (page: Page) => page.getByRole("banner");

test("image reader pages with horizontal swipes", async ({ page, signup }) => {
  await signup();
  const bookId = await bookIdFor(page, "sample.cbz");
  await page.goto(`/ui/books/${bookId}/read`);
  await expect(header(page).getByText("1 / 4")).toBeVisible();

  await swipe(page, 300, 90);
  await expect(header(page).getByText("2 / 4")).toBeVisible();
  await swipe(page, 90, 300);
  await expect(header(page).getByText("1 / 4")).toBeVisible();

  // A short drag is not a swipe.
  await swipe(page, 200, 180);
  await expect(header(page).getByText("1 / 4")).toBeVisible();
});

test("image reader swipe follows RTL direction", async ({ page, signup }) => {
  await signup();
  const bookId = await bookIdFor(page, "sample.cbz");
  const res = await page.request.patch(`/api/books/${bookId}/progress`, {
    data: { settings: { direction: "rtl" } },
  });
  expect(res.ok()).toBeTruthy();
  await page.goto(`/ui/books/${bookId}/read`);
  await expect(header(page).getByText("1 / 4")).toBeVisible();

  await swipe(page, 90, 300);
  await expect(header(page).getByText("2 / 4")).toBeVisible();
});

test("PDF reader pages with horizontal swipes", async ({ page, signup }) => {
  await signup();
  const bookId = await bookIdFor(page, "sample.pdf");
  await page.goto(`/ui/books/${bookId}/read`);
  await expect(header(page).getByText("1 / 20")).toBeVisible();

  await swipe(page, 300, 90);
  await expect(header(page).getByText("2 / 20")).toBeVisible();
});

test.describe("EPUB reader", () => {
  async function openEpub(page: Page) {
    await page.goto(`/ui/books/${await bookIdFor(page, "sample.epub")}/read`);
    const scrubber = page.getByRole("slider");
    await expect(scrubber).toBeVisible({ timeout: 15_000 });
    // Let foliate settle on its first relocate before sampling.
    await page.waitForTimeout(500);
    return { scrubber, initial: await scrubber.inputValue() };
  }

  test("foliate pages on a swipe inside the book", async ({ page, signup }) => {
    await signup();
    const { scrubber, initial } = await openEpub(page);
    await swipe(page, 280, 110);
    await expect(scrubber).not.toHaveValue(initial);
  });

  test("a swipe over the edge tap zone also pages", async ({ page, signup }) => {
    await signup();
    const { scrubber, initial } = await openEpub(page);
    await swipe(page, 380, 200);
    await expect(scrubber).not.toHaveValue(initial);
  });
});
