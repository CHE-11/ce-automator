// Optional timing probe. Read just the centre of the foreground guest window
// while switching between two fixed-colour test pages. No images are saved.
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;

public static class GuestPixel {
    [StructLayout(LayoutKind.Sequential)]
    private struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    private struct Point { public int X, Y; }
    [DllImport("user32.dll")] private static extern bool ClientToScreen(IntPtr hwnd, ref Point pt);
    [DllImport("user32.dll")] private static extern IntPtr WindowFromPoint(Point pt);
    [DllImport("user32.dll")] private static extern IntPtr GetAncestor(IntPtr hwnd, uint flag);
    [DllImport("user32.dll")] private static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] private static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] private static extern IntPtr GetDC(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern int ReleaseDC(IntPtr hwnd, IntPtr dc);
    [DllImport("gdi32.dll")] private static extern uint GetPixel(IntPtr dc, int x, int y);

    // 0 is the red guest page, 1 the blue one, 2 neither. Never report RGB data.
    private static int Page(IntPtr hwnd) {
        Rect rect;
        if (hwnd == IntPtr.Zero || GetForegroundWindow() != hwnd || !GetClientRect(hwnd, out rect))
            throw new InvalidOperationException("Bring the test guest to the foreground.");
        // The parent DC can omit WebView2's child surface. Sample the
        // composed point only if it belongs to this guest or one of its children.
        var pt = new Point { X = rect.Right / 2, Y = rect.Bottom / 2 };
        if (!ClientToScreen(hwnd, ref pt) || GetAncestor(WindowFromPoint(pt), 2) != hwnd)
            throw new InvalidOperationException("The test window is obscured.");
        var dc = GetDC(IntPtr.Zero);
        if (dc == IntPtr.Zero) throw new InvalidOperationException("Guest window has no DC.");
        try {
            uint pixel = GetPixel(dc, pt.X, pt.Y);
            if (pixel == 0xffffffff) throw new InvalidOperationException("Guest pixel unavailable.");
            int red = (int)(pixel & 255), blue = (int)((pixel >> 16) & 255);
            return red - blue > 100 ? 0 : blue - red > 100 ? 1 : 2;
        } finally { ReleaseDC(IntPtr.Zero, dc); }
    }

    public static Task<long[]> Observe(IntPtr hwnd, int target) {
        if (Page(hwnd) != 1 - target) throw new InvalidOperationException("Outgoing test colour missing.");
        return Task.Run(() => {
            var clock = Stopwatch.StartNew();
            long other = 0;
            while (clock.ElapsedMilliseconds < 3000) {
                int page = Page(hwnd);
                if (page == target) return new long[] { DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(), other };
                if (page == 2) other++;
                Thread.Sleep(1);
            }
            throw new TimeoutException("Incoming test colour missing.");
        });
    }
}
