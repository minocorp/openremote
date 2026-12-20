using System.Xml.Linq;

namespace OpenRemote.Core.Tests.Support;

internal static class Repo
{
    public static IReadOnlyList<string> Languages { get; } = ["en", "ko"];

    public static string Root { get; } = Find();

    public static string App => Path.Combine(Root, "apps", "windows", "App");

    public static ReswTables Strings { get; } = new(Path.Combine(App, "generated", "Strings"));

    public static IReadOnlyList<string> Fixtures(string language) =>
        [.. Directory.GetFiles(Generated(language), "*.json").Select(Path.GetFileNameWithoutExtension).OfType<string>().Order()];

    public static string Fixture(string language, string name) => Path.Combine(Generated(language), name + ".json");

    private static string Generated(string language) => Path.Combine(Root, "design", "states", "generated", language);

    private static string Find()
    {
        var directory = new DirectoryInfo(AppContext.BaseDirectory);
        while (directory is not null && !Directory.Exists(Path.Combine(directory.FullName, "design", "states", "generated")))
        {
            directory = directory.Parent;
        }
        return directory?.FullName ?? throw new DirectoryNotFoundException("design/states/generated");
    }
}

internal sealed class ReswTables(string folder) : IStringTable
{
    private readonly Dictionary<string, Dictionary<string, string>> tables = Directory.GetDirectories(folder)
        .ToDictionary(region => Path.GetFileName(region).Split('-')[0], region => Load(Path.Combine(region, "Resources.resw")));

    public IReadOnlyCollection<string> Languages => tables.Keys;

    public IReadOnlyCollection<string> Keys(string language) => tables[language].Keys;

    public string? Find(string language, string key) => tables.GetValueOrDefault(language)?.GetValueOrDefault(key);

    private static Dictionary<string, string> Load(string path) =>
        XDocument.Load(path).Root?.Elements("data")
            .ToDictionary(data => (string?)data.Attribute("name") ?? "", data => (string?)data.Element("value") ?? "")
        ?? [];
}

internal sealed class NoStrings : IStringTable
{
    public string? Find(string language, string key) => null;
}
