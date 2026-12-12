using System.Collections.Generic;
using System.Runtime.Serialization.Json;

namespace Mumo.Setup;

internal static class Ui
{
    // WPF and the MSI builder share the setup catalog.
    public static readonly IReadOnlyDictionary<string, string> Text = Load();

    private static Dictionary<string, string> Load()
    {
        using var stream = typeof(Ui).Assembly.GetManifestResourceStream("installer.json");
        var reader = new DataContractJsonSerializer(typeof(Dictionary<string, string>),
            new DataContractJsonSerializerSettings { UseSimpleDictionaryFormat = true });
        return (Dictionary<string, string>)reader.ReadObject(stream);
    }
}
