using System;
using System.IO;
using Microsoft.Win32;

namespace Mumo.Setup;

internal static class InstallFolderResolver
{
    public const string Key = @"Software\Mumo\Setup";
    public static string Default => Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", "Mumo");

    // The MSI owns this value. Burn's related-bundle variables are not available
    // for every repair or when a previous bundle registration has been lost.
    public static string? Installed => Registry.GetValue(
        @"HKEY_CURRENT_USER\" + Key, "InstallFolder", null) as string;

    public static string Normalize(string path)
    {
        var value = path.Trim().Replace('/', '\\');
        if (value.Length < 4 || !char.IsLetter(value[0]) || value[1] != ':' || value[2] != '\\'
            || value.IndexOfAny(new[] { '*', '?', '"', '<', '>', '|' }) != -1
            || value.IndexOf(':', 2) != -1)
            throw new ArgumentException();

        var full = Path.GetFullPath(value).TrimEnd('\\');
        if (full.Length <= 3 || File.Exists(full) || full.Length > 220)
            throw new ArgumentException();
        return full;
    }
}
