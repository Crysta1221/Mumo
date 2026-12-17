using System.Collections.Generic;
using System.Globalization;
using System.Runtime.Serialization.Json;

namespace Mumo.Setup;

internal static class Ui
{
    // WPF and the MSI builder share the setup catalog.
    public static readonly IReadOnlyDictionary<string, string> Text =
        Load(CultureInfo.CurrentUICulture.TwoLetterISOLanguageName == "ja" ? "ja" : "en");

    internal static Dictionary<string, string> Load(string language)
    {
        using var stream = typeof(Ui).Assembly.GetManifestResourceStream(language + ".installer.json");
        var reader = new DataContractJsonSerializer(typeof(Dictionary<string, string>),
            new DataContractJsonSerializerSettings { UseSimpleDictionaryFormat = true });
        return (Dictionary<string, string>)reader.ReadObject(stream);
    }
}
