export const desktopWidth = 768;
export const sidebarDefault = 240;
export const sidebarMin = 180;
export const sidebarMax = 460;
export const readingMax = 2200;

const gutter = 14;
const gap = 8;
const noticeMinWidth = 260;

export function sidebarLimit(viewport: number, documentLeft?: number): number {
  if (viewport < desktopWidth) return sidebarDefault;
  if (documentLeft === undefined) return sidebarMax;
  return Math.max(sidebarMin, Math.min(sidebarMax, Math.floor(documentLeft - 16)));
}

export function readingWidth(requested: number, available = readingMax): number {
  const cap = Math.min(readingMax, Math.round(available));
  return Math.min(cap, Math.max(Math.min(cap, 460), Math.round(requested)));
}

export function dockSpace(region: number, sidebar: number, capsule: number, content: number, insetLeft: number, insetRight: number, contentLeft: number) {
  const statusLeft = region - sidebar >= 300 ? sidebar + gutter : gutter;
  const start = capsule ? statusLeft + capsule + gap : gutter;
  const end = region - gutter;
  return {
    statusLeft,
    start,
    noticeStart: statusLeft + (capsule ? capsule + gap : 0),
    end,
    center: contentLeft + ((content || region) + insetLeft - insetRight) / 2,
    width: Math.max(0, Math.min(end - start, content - insetLeft - insetRight)),
  };
}

export function placeDock(space: ReturnType<typeof dockSpace>, width: number, height: number, visible: boolean, capsuleHeight: number) {
  const half = width / 2;
  const center = Math.min(space.end - half, Math.max(space.start + half, space.center));
  const noticeEnd = half ? center - half - gap : space.end;
  const noticesStacked = noticeEnd - space.noticeStart < noticeMinWidth;
  const besideToolbar = half > 0 && !noticesStacked;
  return {
    dockCenter: center,
    statusRight: besideToolbar ? space.end + gutter - noticeEnd : gutter,
    noticesStacked,
    noticeLift: noticesStacked ? Math.max(height, capsuleHeight) + gap : 0,
    readingBottom: visible && !besideToolbar ? height + 70 : 76,
  };
}
