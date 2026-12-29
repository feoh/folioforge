//! Command languages: awk and PowerShell.
use super::TokenKind::{
    Alert, BuiltIn, Character, Comment, ControlFlow, Documentation, Error, Float, Function,
    Keyword, Normal, Number, Operator, Preprocessor, SpecialChar, SpecialString, String, Tag, Type,
    Variable, VerbatimString,
};
use super::table::{Go, Grammar, context, first, include, line_comment, look, rule, words};

pub(super) static POWERSHELL: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("<#", Comment).enter("comment"),
            rule("#", Comment).enter("line comment"),
            words(
                ControlFlow,
                "break catch class continue do else elseif exit finally for foreach if process \
                 return switch throw try until while",
            ),
            words(
                Keyword,
                "begin data dynamicparam end filter function in inlinescript parallel param \
                 sequence trap using workflow",
            ),
            words(
                Function,
                "Add-Computer Add-Content Add-History Add-Member Add-PSSnapin Add-Type \
                 Checkpoint-Computer Clear-Content Clear-EventLog Clear-History Clear-Item \
                 Clear-ItemProperty Clear-RecycleBin Clear-Variable Compare-Object \
                 Complete-Transaction Connect-PSSession Connect-WSMan Convert-Path \
                 ConvertFrom-Csv ConvertFrom-Json ConvertFrom-SecureString \
                 ConvertFrom-StringData ConvertTo-Csv ConvertTo-Html ConvertTo-Json \
                 ConvertTo-SecureString ConvertTo-Xml Copy-Item Copy-ItemProperty \
                 Debug-Process Disable-PSBreakpoint Disable-PSRemoting Disconnect-PSSession \
                 Enable-PSBreakpoint Enable-PSRemoting Enter-PSSession Exit-PSSession \
                 Export-Alias Export-Clixml Export-Console Export-Csv Export-FormatData \
                 Export-ModuleMember Export-PSSession ForEach-Object Format-Custom \
                 Format-List Format-Table Format-Wide Get-Acl Get-Alias \
                 Get-AuthenticodeSignature Get-ChildItem Get-CimInstance Get-Clipboard \
                 Get-Command Get-ComputerRestorePoint Get-Content Get-Counter Get-Credential \
                 Get-Culture Get-Date Get-Event Get-EventLog Get-EventSubscriber \
                 Get-ExecutionPolicy Get-FormatData Get-Help Get-History Get-Host Get-HotFix \
                 Get-Item Get-ItemProperty Get-ItemPropertyValue Get-Job Get-Location \
                 Get-Member Get-Module Get-PSBreakpoint Get-PSCallStack Get-PSDrive \
                 Get-PSProvider Get-PSSession Get-PSSnapin Get-Package Get-PackageProvider \
                 Get-PfxCertificate Get-Process Get-Random Get-Runspace Get-Service \
                 Get-TraceSource Get-Transaction Get-TypeData Get-UICulture Get-Unique \
                 Get-Variable Get-WinEvent Get-WmiObject Group-Object Import-Alias \
                 Import-Clixml Import-Counter Import-Csv Import-LocalizedData Import-Module \
                 Import-PSSession Install-Package Invoke-CimMethod Invoke-Command \
                 Invoke-Expression Invoke-History Invoke-Item Invoke-RestMethod \
                 Invoke-WSManAction Invoke-WebRequest Invoke-WmiMethod Join-Path \
                 Limit-EventLog Measure-Command Measure-Object Move-Item Move-ItemProperty \
                 New-Alias New-Event New-EventLog New-Item New-ItemProperty New-Module \
                 New-ModuleManifest New-Object New-PSDrive New-PSSession New-PSSessionOption \
                 New-Service New-TimeSpan New-Variable New-WebServiceProxy Out-Default \
                 Out-File Out-GridView Out-Host Out-Null Out-Printer Out-String Pop-Location \
                 Push-Location Read-Host Receive-Job Register-EngineEvent \
                 Register-ObjectEvent Register-PSSessionConfiguration Register-WmiEvent \
                 Remove-Computer Remove-Event Remove-EventLog Remove-Item Remove-ItemProperty \
                 Remove-Job Remove-Module Remove-PSBreakpoint Remove-PSDrive Remove-PSSession \
                 Remove-PSSnapin Remove-TypeData Remove-Variable Remove-WmiObject \
                 Rename-Computer Rename-Item Rename-ItemProperty \
                 Reset-ComputerMachinePassword Resolve-Path Restart-Computer Restart-Service \
                 Restore-Computer Resume-Job Resume-Service Save-Help Select-Object \
                 Select-String Select-Xml Send-MailMessage Set-Acl Set-Alias \
                 Set-AuthenticodeSignature Set-CimInstance Set-Clipboard Set-Content Set-Date \
                 Set-ExecutionPolicy Set-Item Set-ItemProperty Set-Location Set-PSBreakpoint \
                 Set-PSDebug Set-PSSessionConfiguration Set-Service Set-StrictMode \
                 Set-TraceSource Set-Variable Set-WmiInstance Show-Command Show-EventLog \
                 Sort-Object Split-Path Start-Job Start-Process Start-Service Start-Sleep \
                 Start-Transaction Start-Transcript Stop-Computer Stop-Job Stop-Process \
                 Stop-Service Stop-Transcript Suspend-Job Suspend-Service Tee-Object \
                 Test-ComputerSecureChannel Test-Connection Test-ModuleManifest Test-Path \
                 Trace-Command Unblock-File Undo-Transaction Unregister-Event \
                 Unregister-PSSessionConfiguration Update-FormatData Update-Help Update-List \
                 Update-TypeData Use-Transaction Wait-Debugger Wait-Event Wait-Job \
                 Wait-Process Where-Object Write-Debug Write-Error Write-EventLog Write-Host \
                 Write-Information Write-Output Write-Progress Write-Verbose Write-Warning ac \
                 asnp cat cd chdir clc clear clhy cli clp cls clv cnsn compare copy cp cpi \
                 cpp curl cvpa dbp del diff dir dnsn ebp echo epal epcsv epsn erase etsn exsn \
                 fc fl ft fw gal gbp gc gci gcm gcs gdr ghy gi gjb gl gm gmo gp gps group gsn \
                 gsnp gsv gu gv gwmi h history icm iex ihy ii ipal ipcsv ipmo ipsn irm ise \
                 iwmi iwr kill lp ls man md measure mi mount move mp mv nal ndr ni nmo npssc \
                 nsn nv ogv oh popd ps pushd pwd r rbp rcjb rcsn rd rdr ren ri rjb rm rmdir \
                 rmo rni rnp rp rsn rsnp rujb rv rvpa rwmi sajb sal saps sasv sbp sc select \
                 set shcm si sl sleep sls sort sp spjb spps spsv start sujb sv swmi tee trcm \
                 type wget where where-object wjb write",
            ),
            words(
                Type,
                "bool byte char decimal double float int long object sbyte short string switch \
                 uint ulong ushort",
            ),
            rule("@\"$", VerbatimString).enter("expanding here-string"),
            rule("@'$", VerbatimString).enter("here-string"),
            rule("\"", String).enter("string"),
            rule("'", String).enter("raw string"),
            rule(r"[a-zA-Z_]\w*(?:-\w+)+", Normal),
            rule(r"\b0[xX][0-9a-fA-F]+", Number).enter("suffix"),
            rule(r"\b\d+\.\d+(?:[eE][-+]?\d+)?", Number).enter("suffix"),
            rule(r"\b\d+(?:[eE][-+]?\d+)?", Number).enter("suffix"),
            include("variables"),
            rule(
                r"(-(?:[ci]?(?:contains|eq|ge|gt|le|like|lt|match|ne|notcontains|notlike|notmatch|replace|split)|and|as|band|bor|bxor|is|isnot|join|not|or|xor))\b",
                Operator,
            ),
            rule(r"(\.)[\pL_]", Operator).enter("member"),
            rule("@\\(", Operator),
            rule(r"(\[)(?i:switch)\]", Operator).enter("switch type"),
            rule(r"[-!%&()*+,./:;<=>?\[\]^{|}~]", Operator),
        ],
    ),
    context("suffix", Normal, &[
        rule(r"\.\.", Operator).leave(),
        rule(r"\.", Number),
        rule(r"[a-zA-Z]+", Type).leave(),
    ])
    .otherwise(Go::Leave(1))
    .line_end(Go::Leave(1)),
    context("switch type", Normal, &[rule(r"\w+", Type).leave()]),
    context("member", Normal, &[rule(r"\w+", Function).leave()]).otherwise(Go::Leave(1)),
    context(
        "variables",
        Normal,
        &[
            rule(r"\$\{", Preprocessor).enter("variable in braces"),
            rule(
                r"(?i)\$(?:alias|env|function|global|local|private|script|using|variable)\b",
                Variable,
            )
            .enter("scope"),
            rule(r"\$(?:[$?^]|\w+)", Variable),
        ],
    ),
    context(
        "scope",
        Normal,
        &[
            rule("(:)[^:]", Operator).swap("name in scope"),
        ],
    )
    .otherwise(Go::Leave(1))
    .line_end(Go::Leave(1)),
    context("name in scope", Normal, &[rule(r"\w+", Variable).leave()]).otherwise(Go::Leave(1)),
    context(
        "variable in braces",
        Variable,
        &[rule(r"\}", Preprocessor).leave()],
    ),
    context(
        "string",
        String,
        &[
            rule("`.", Character),
            rule("\"\"", Character),
            rule("\"", String).leave(),
            include("in strings"),
        ],
    ),
    context(
        "in strings",
        String,
        &[
            rule(r"\$\(", Operator).enter("substitution"),
            include("variables"),
        ],
    ),
    context(
        "substitution",
        Normal,
        &[
            rule(r"\(", Operator).enter("substitution"),
            rule(r"\)", Operator).leave(),
            include("code"),
        ],
    ),
    context(
        "raw string",
        String,
        &[rule("''", Character), rule("'", String).leave()],
    ),
    context(
        "expanding here-string",
        VerbatimString,
        &[rule("^\"@", VerbatimString).leave(), include("in strings")],
    ),
    context(
        "here-string",
        VerbatimString,
        &[rule("^'@", VerbatimString).leave()],
    ),
    context(
        "comment",
        Comment,
        &[
            rule("#>", Comment).leave(),
            first(r"\.", Operator).enter("help keyword"),
            rule(r"\b(?:TODO|FIXME|NOTE|BUG|HACK)\b", Alert),
        ],
    ),
    context(
        "help keyword",
        SpecialString,
        &[
            rule(r"[A-Z]+", Documentation).swap("help argument"),
            look("", Go::Leave(1)),
        ],
    )
    .line_end(Go::Leave(1)),
    context("help argument", SpecialString, &[]).line_end(Go::Leave(1)),
    line_comment("line comment"),
])
.separators("!%&()*+,./:;<=>?[\\]^{|}~")
.ignores_case();

pub(super) static AWK: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("#", Comment).enter("line comment"),
            words(
                ControlFlow,
                "BEGIN BEGINFILE END ENDFILE break case continue default do else exit for if \
                 return switch while",
            ),
            words(
                Keyword,
                "delete function getline in next nextfile print printf",
            ),
            words(
                BuiltIn,
                "ARGC ARGIND ARGV BINMODE CONVFMT ENVIRON ERRNO FIELDWIDTHS FILENAME FNR FPAT FS \
                 IGNORECASE LINT NF NR OFMT OFS ORS PROCINFO RLENGTH RS RSTART RT SUBSEP \
                 TEXTDOMAIN",
            ),
            words(
                Function,
                "and asort asorti atan2 bindtextdomain close compl cos dcgettext exp fflush \
                 gensub gsub index int isarray length log lshift match mktime or patsplit rand \
                 rshift sin split sprintf sqrt srand strftime strtonum sub substr system systime \
                 tolower toupper typeof xor",
            ),
            first("/", Tag).enter("pattern"),
            rule(r"([~=(,])\s*/", Operator).enter("before a pattern"),
            rule("\"", String).enter("string"),
            rule(r"\$\w+", Type),
            rule(r"\b\d+\.\d*(?:[eE][-+]?\d+)?", Float),
            rule(r"\.\d+(?:[eE][-+]?\d+)?", Float),
            rule(r"\b\d+", Number),
            rule(r"[-+*/%^!&|=<>?:~,;(){}@]", Operator),
        ],
    ),
    context(
        "before a pattern",
        Normal,
        &[rule(r"\s+", Normal), rule("/", Tag).swap("pattern")],
    ),
    context(
        "pattern",
        SpecialString,
        &[
            rule("/", Tag).leave(),
            rule(r"\\", Tag).enter("escape in a pattern"),
            rule(r"\[\^?", Tag).enter("set in a pattern"),
            rule(r"[.^$|*+?()\[\]]", Tag),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "escape in a pattern",
        SpecialChar,
        &[rule(".", SpecialChar).leave()],
    )
    .line_end(Go::Leave(1)),
    context(
        "set in a pattern",
        SpecialString,
        &[
            rule(r"\]", Tag).leave(),
            rule(r"\\", Tag).enter("escape in a pattern"),
        ],
    ),
    context(
        "string",
        String,
        &[
            rule(
                r"\\(?:[abfnrtv\\]|x[0-9a-fA-F]{1,2}|[0-7]{1,3})",
                SpecialChar,
            ),
            rule(r"\\", SpecialChar).enter("bad escape"),
            rule("\"", String).leave(),
        ],
    ),
    context("bad escape", Error, &[rule(".", Error).leave()]).line_end(Go::Leave(1)),
    line_comment("line comment"),
]);
