using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Text.RegularExpressions;
using System.Windows;
using System.Windows.Documents;

namespace Mumo.Setup;

public partial class PrivacyWindow : Window
{
    internal PrivacyWindow(Window owner)
    {
        InitializeComponent();
        Owner = owner;
        Title = Ui.Text["privacy"];
        OkButton.Content = Ui.Text["ok"];
        Width = Math.Min(owner.ActualWidth, SystemParameters.WorkArea.Width);
        Height = Math.Min(560, SystemParameters.WorkArea.Height);

        using var stream = typeof(PrivacyWindow).Assembly.GetManifestResourceStream("Mumo.PRIVACY.md");
        using var reader = new StreamReader(stream);
        RenderPolicy(reader);
    }

    private void Ok_Click(object sender, RoutedEventArgs e) => Close();

    // Render the Markdown subset used by the embedded policy without loading web content.
    private void RenderPolicy(TextReader reader)
    {
        Paragraph? paragraph = null;
        List? bullets = null;
        while (reader.ReadLine() is string line)
        {
            var bullet = Regex.Match(line, @"^ {0,3}[-*+]\s+(.+)$");
            if (bullet.Success)
            {
                if (bullets == null)
                {
                    bullets = new List
                    {
                        MarkerStyle = TextMarkerStyle.Disc,
                        Padding = new Thickness(22, 0, 0, 0),
                        Margin = new Thickness(0, 0, 0, 8)
                    };
                    Policy.Blocks.Add(bullets);
                }
                var item = new Paragraph { LineHeight = 23, Margin = new Thickness(0) };
                AddInlines(item, bullet.Groups[1].Value);
                bullets.ListItems.Add(new ListItem(item));
                paragraph = null;
                continue;
            }
            bullets = null;

            if (string.IsNullOrWhiteSpace(line))
            {
                paragraph = null;
                continue;
            }

            var fence = Regex.Match(line, @"^ {0,3}(`{3,}|~{3,}).*$");
            if (fence.Success || line.TrimStart().StartsWith("<pre>", StringComparison.OrdinalIgnoreCase))
            {
                Policy.Blocks.Add(ReadCodeBlock(reader, line, fence.Groups[1].Value));
                paragraph = null;
                continue;
            }

            var heading = Regex.Match(line, @"^(#{1,6})\s+(.+)$");
            if (heading.Success)
            {
                bool title = heading.Groups[1].Length == 1;
                var block = new Paragraph
                {
                    FontSize = title ? 22 : 17,
                    FontWeight = FontWeights.SemiBold,
                    Margin = new Thickness(0, title ? 0 : 16, 0, 8)
                };
                AddInlines(block, heading.Groups[2].Value);
                Policy.Blocks.Add(block);
                paragraph = null;
                continue;
            }

            if (paragraph == null)
            {
                paragraph = new Paragraph { LineHeight = 23, Margin = new Thickness(0, 0, 0, 8) };
                Policy.Blocks.Add(paragraph);
            }
            else if (paragraph.Inlines.LastInline is not LineBreak)
            {
                paragraph.Inlines.Add(new Run(" "));
            }

            AddInlines(paragraph, line.TrimEnd());
            if (line.EndsWith("  ", StringComparison.Ordinal) && paragraph.Inlines.LastInline is not LineBreak)
                paragraph.Inlines.Add(new LineBreak());
        }
    }

    private static Paragraph ReadCodeBlock(TextReader reader, string line, string marker)
    {
        var lines = new List<string>();
        bool html = marker.Length == 0;
        var closing = html
            ? new Regex("</pre>", RegexOptions.IgnoreCase)
            : new Regex(@"^ {0,3}" + marker[0] + "{" + marker.Length + @",}\s*$");
        string? code = html ? line.TrimStart().Substring("<pre>".Length) : null;
        if (string.IsNullOrEmpty(code))
            code = reader.ReadLine();

        while (code != null)
        {
            var end = closing.Match(code);
            if (end.Success)
            {
                if (end.Index > 0)
                    lines.Add(code.Substring(0, end.Index));
                break;
            }
            lines.Add(code);
            code = reader.ReadLine();
        }

        return new Paragraph(new Run(string.Join("\n", lines)))
        {
            FontFamily = new System.Windows.Media.FontFamily("Consolas"),
            Background = SystemColors.ControlBrush,
            Foreground = SystemColors.ControlTextBrush,
            Padding = new Thickness(12, 8, 12, 8),
            Margin = new Thickness(0, 2, 0, 10),
            LineHeight = 21
        };
    }

    private static void AddInlines(Paragraph paragraph, string text)
    {
        const string pattern = @"<br\s*/?>|\[([^\]]+)\]\((https://[^\s)]+)\)|\*\*(.+?)\*\*|`([^`]+)`";
        int start = 0;
        foreach (Match match in Regex.Matches(text, pattern, RegexOptions.IgnoreCase))
        {
            if (match.Index > start)
                paragraph.Inlines.Add(new Run(text.Substring(start, match.Index - start)));

            if (match.Groups[1].Success)
            {
                var link = new Hyperlink(new Run(match.Groups[1].Value)) { ToolTip = match.Groups[2].Value };
                if (Uri.TryCreate(match.Groups[2].Value, UriKind.Absolute, out var url))
                {
                    link.Click += (_, _) => Process.Start(new ProcessStartInfo(url.AbsoluteUri) { UseShellExecute = true });
                }
                paragraph.Inlines.Add(link);
            }
            else if (match.Groups[3].Success)
                paragraph.Inlines.Add(new Bold(new Run(match.Groups[3].Value)));
            else if (match.Groups[4].Success)
                paragraph.Inlines.Add(new Run(match.Groups[4].Value)
                {
                    FontFamily = new System.Windows.Media.FontFamily("Consolas"),
                    Background = SystemColors.ControlBrush,
                    Foreground = SystemColors.ControlTextBrush
                });
            else
                paragraph.Inlines.Add(new LineBreak());

            start = match.Index + match.Length;
        }
        if (start < text.Length)
            paragraph.Inlines.Add(new Run(text.Substring(start)));
    }
}
