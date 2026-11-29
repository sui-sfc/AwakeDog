using System.Drawing.Drawing2D;
using System.Runtime.InteropServices;
using AwakeDog.Core.Models;

namespace AwakeDog.UI;

/// <summary>
/// Generates crisp programmatic AwakeDog icons for each operational state
/// without relying on external binary icon assets.
/// </summary>
public static class TrayIconFactory
{
    public static Icon CreateStateIcon(AwakeState state, int size = 32)
    {
        using var bitmap = new Bitmap(size, size);
        using var g = Graphics.FromImage(bitmap);

        g.SmoothingMode = SmoothingMode.AntiAlias;
        g.PixelOffsetMode = PixelOffsetMode.HighQuality;
        g.Clear(Color.Transparent);

        var (badgeColor, coatColor, earInnerColor) = state switch
        {
            AwakeState.PreventingSleep => (
                Color.FromArgb(22, 163, 74),    // Emerald green
                Color.FromArgb(245, 184, 92),   // Warm Shiba gold
                Color.FromArgb(217, 134, 48)),
            AwakeState.Idle => (
                Color.FromArgb(37, 99, 235),    // Calm blue
                Color.FromArgb(240, 190, 114),
                Color.FromArgb(204, 144, 68)),
            _ => (
                Color.FromArgb(100, 116, 139),  // Muted slate gray
                Color.FromArgb(203, 213, 225),  // Soft gray-cream
                Color.FromArgb(148, 163, 184)),
        };

        float s = size;

        // Outer circular badge
        using (var badgeBrush = new SolidBrush(badgeColor))
        {
            g.FillEllipse(badgeBrush, s * 0.04f, s * 0.04f, s * 0.92f, s * 0.92f);
        }

        // Pointed Shiba ears
        PointF[] leftEar =
        [
            new(s * 0.24f, s * 0.44f),
            new(s * 0.26f, s * 0.16f),
            new(s * 0.44f, s * 0.30f),
        ];
        PointF[] rightEar =
        [
            new(s * 0.76f, s * 0.44f),
            new(s * 0.74f, s * 0.16f),
            new(s * 0.56f, s * 0.30f),
        ];

        using (var coatBrush = new SolidBrush(coatColor))
        using (var earInnerBrush = new SolidBrush(earInnerColor))
        {
            g.FillPolygon(coatBrush, leftEar);
            g.FillPolygon(coatBrush, rightEar);

            PointF[] leftInner =
            [
                new(s * 0.27f, s * 0.38f),
                new(s * 0.28f, s * 0.22f),
                new(s * 0.39f, s * 0.31f),
            ];
            PointF[] rightInner =
            [
                new(s * 0.73f, s * 0.38f),
                new(s * 0.72f, s * 0.22f),
                new(s * 0.61f, s * 0.31f),
            ];
            g.FillPolygon(earInnerBrush, leftInner);
            g.FillPolygon(earInnerBrush, rightInner);

            // Dog head
            g.FillEllipse(coatBrush, s * 0.20f, s * 0.26f, s * 0.60f, s * 0.54f);
        }

        // Cream cheeks / muzzle area
        using (var creamBrush = new SolidBrush(Color.FromArgb(255, 248, 236)))
        {
            g.FillEllipse(creamBrush, s * 0.28f, s * 0.48f, s * 0.44f, s * 0.30f);
        }

        // Eyes
        if (state == AwakeState.Disabled)
        {
            // Sleeping closed eyes
            using var eyePen = new Pen(Color.FromArgb(30, 41, 59), Math.Max(1.5f, s * 0.065f))
            {
                StartCap = LineCap.Round,
                EndCap = LineCap.Round,
            };
            g.DrawArc(eyePen, s * 0.31f, s * 0.42f, s * 0.13f, s * 0.10f, 15, 150);
            g.DrawArc(eyePen, s * 0.56f, s * 0.42f, s * 0.13f, s * 0.10f, 15, 150);
        }
        else
        {
            // Alert open eyes
            var eyeSize = state == AwakeState.PreventingSleep ? s * 0.12f : s * 0.10f;
            using var eyeBrush = new SolidBrush(Color.FromArgb(20, 24, 31));
            using var glintBrush = new SolidBrush(Color.White);

            g.FillEllipse(eyeBrush, s * 0.33f, s * 0.42f, eyeSize, eyeSize);
            g.FillEllipse(eyeBrush, s * 0.55f, s * 0.42f, eyeSize, eyeSize);

            if (state == AwakeState.PreventingSleep)
            {
                var glint = s * 0.042f;
                g.FillEllipse(glintBrush, s * 0.355f, s * 0.44f, glint, glint);
                g.FillEllipse(glintBrush, s * 0.575f, s * 0.44f, glint, glint);
            }
        }

        // Nose
        using (var noseBrush = new SolidBrush(Color.FromArgb(30, 30, 35)))
        {
            g.FillEllipse(noseBrush, s * 0.44f, s * 0.55f, s * 0.12f, s * 0.09f);
        }

        // Active status dot in bottom-right corner when preventing sleep
        if (state == AwakeState.PreventingSleep)
        {
            using var ringBrush = new SolidBrush(Color.White);
            using var dotBrush = new SolidBrush(Color.FromArgb(250, 204, 21));
            g.FillEllipse(ringBrush, s * 0.66f, s * 0.66f, s * 0.30f, s * 0.30f);
            g.FillEllipse(dotBrush, s * 0.71f, s * 0.71f, s * 0.20f, s * 0.20f);
        }

        var hIcon = bitmap.GetHicon();
        try
        {
            using var tempIcon = Icon.FromHandle(hIcon);
            return (Icon)tempIcon.Clone();
        }
        finally
        {
            _ = DestroyIcon(hIcon);
        }
    }

    [DllImport("user32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool DestroyIcon(IntPtr hIcon);
}
