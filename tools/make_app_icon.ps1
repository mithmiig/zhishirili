# Generate the FanCalendar app icon (rounded blue tile + white calendar page + "fan" glyph).
# Usage: powershell -ExecutionPolicy Bypass -File tools\make_app_icon.ps1 [-Out <ico>] [-Preview <png>]
param(
    [string]$Out = "$PSScriptRoot\..\zhishi-calendar\assets\icon.ico",
    [string]$Preview = ""
)
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @"
using System;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Drawing.Text;
using System.IO;
using System.Collections.Generic;

public static class FanIconGen
{
    static GraphicsPath RoundRect(RectangleF r, float rad)
    {
        float d = rad * 2f;
        var p = new GraphicsPath();
        p.AddArc(r.X, r.Y, d, d, 180, 90);
        p.AddArc(r.Right - d, r.Y, d, d, 270, 90);
        p.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90);
        p.AddArc(r.X, r.Bottom - d, d, d, 90, 90);
        p.CloseFigure();
        return p;
    }

    public static Bitmap Render(int size)
    {
        float s = size / 256f;
        var bmp = new Bitmap(size, size, PixelFormat.Format32bppArgb);
        using (var g = Graphics.FromImage(bmp))
        {
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.PixelOffsetMode = PixelOffsetMode.HighQuality;
            g.InterpolationMode = InterpolationMode.HighQualityBicubic;
            g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;
            g.Clear(Color.Transparent);

            // Rounded blue tile with vertical gradient (same hue as app ACCENT #0067C0)
            var bg = new RectangleF(8f * s, 8f * s, 240f * s, 240f * s);
            using (var path = RoundRect(bg, 56f * s))
            using (var br = new LinearGradientBrush(new PointF(0f, bg.Top), new PointF(0f, bg.Bottom),
                       Color.FromArgb(0x46, 0x9F, 0xF2), Color.FromArgb(0x00, 0x55, 0xAD)))
            {
                g.FillPath(br, path);
            }

            // White calendar page
            var page = new RectangleF(56f * s, 74f * s, 144f * s, 138f * s);
            using (var path = RoundRect(page, 20f * s))
            {
                g.FillPath(Brushes.White, path);
                // Blue header strip clipped inside the rounded page
                g.SetClip(path);
                using (var hb = new SolidBrush(Color.FromArgb(0x00, 0x67, 0xC0)))
                    g.FillRectangle(hb, page.X, page.Y, page.Width, 42f * s);
                g.ResetClip();
            }

            // Two white binding rings
            float[] ringX = new float[] { 96f, 160f };
            foreach (float cx in ringX)
            {
                var rr = new RectangleF((cx - 7f) * s, 60f * s, 14f * s, 42f * s);
                using (var path = RoundRect(rr, 7f * s))
                    g.FillPath(Brushes.White, path);
            }

            // Big glyph in the lower page area (U+51E1 = fan)
            string ch = ((char)0x51E1).ToString();
            using (var f = new Font("Microsoft YaHei", 94f * s, FontStyle.Bold, GraphicsUnit.Pixel))
            using (var sf = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center })
            using (var tb = new SolidBrush(Color.FromArgb(0x00, 0x62, 0xC6)))
            {
                var area = new RectangleF(page.X, page.Y + 32f * s, page.Width, page.Height - 26f * s);
                g.DrawString(ch, f, tb, area, sf);
            }
        }
        return bmp;
    }

    static byte[] PngBytes(Bitmap b)
    {
        using (var ms = new MemoryStream())
        {
            b.Save(ms, ImageFormat.Png);
            return ms.ToArray();
        }
    }

    static byte[] DibBytes(Bitmap b)
    {
        int w = b.Width, h = b.Height;
        int xorBytes = w * h * 4;
        int andRow = ((w + 31) / 32) * 4;
        int andBytes = andRow * h;
        using (var ms = new MemoryStream())
        using (var bw = new BinaryWriter(ms))
        {
            bw.Write((int)40);
            bw.Write((int)w);
            bw.Write((int)(h * 2));
            bw.Write((short)1);
            bw.Write((short)32);
            bw.Write((int)0);
            bw.Write((int)(xorBytes + andBytes));
            bw.Write((int)0); bw.Write((int)0); bw.Write((int)0); bw.Write((int)0);
            for (int y = h - 1; y >= 0; y--)
                for (int x = 0; x < w; x++)
                {
                    Color c = b.GetPixel(x, y);
                    bw.Write(c.B);
                    bw.Write(c.G);
                    bw.Write(c.R);
                    bw.Write(c.A);
                }
            bw.Write(new byte[andBytes]);
            return ms.ToArray();
        }
    }

    public static void SaveIco(string path, int[] sizes)
    {
        var entries = new List<KeyValuePair<int, byte[]>>();
        foreach (int sz in sizes)
        {
            using (var bmp = Render(sz))
            {
                byte[] data = sz >= 256 ? PngBytes(bmp) : DibBytes(bmp);
                entries.Add(new KeyValuePair<int, byte[]>(sz, data));
            }
        }
        using (var fs = new FileStream(path, FileMode.Create))
        using (var bw = new BinaryWriter(fs))
        {
            bw.Write((short)0);
            bw.Write((short)1);
            bw.Write((short)entries.Count);
            int offset = 6 + 16 * entries.Count;
            foreach (var e in entries)
            {
                int sz = e.Key;
                bw.Write((byte)(sz >= 256 ? 0 : sz));
                bw.Write((byte)(sz >= 256 ? 0 : sz));
                bw.Write((byte)0);
                bw.Write((byte)0);
                bw.Write((short)1);
                bw.Write((short)32);
                bw.Write((int)e.Value.Length);
                bw.Write((int)offset);
                offset += e.Value.Length;
            }
            foreach (var e in entries) bw.Write(e.Value);
        }
    }

    public static void SavePreview(string path, int size)
    {
        using (var bmp = Render(size)) bmp.Save(path, ImageFormat.Png);
    }
}
"@
$sizes = @(16, 20, 24, 32, 40, 48, 64, 128, 256)
[FanIconGen]::SaveIco($Out, $sizes)
Write-Output ("icon written: " + $Out + " (" + (Get-Item -LiteralPath $Out).Length + " bytes)")
if ($Preview -ne "") {
    [FanIconGen]::SavePreview($Preview, 256)
    Write-Output ("preview written: " + $Preview)
}
