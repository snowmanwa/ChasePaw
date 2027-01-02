# Collect actual active native runtime license texts. No network fetches and no
# change to Cargo.lock: this script must be called after the lock was frozen.
param(
    [Parameter(Mandatory)][string]$MetadataFile,
    [Parameter(Mandatory)][string]$RepositoryRoot,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [string]$Target='x86_64-pc-windows-msvc',
    [string]$VerifiedSourcesDirectory=(Join-Path $PSScriptRoot 'verified-license-sources')
)
$ErrorActionPreference='Stop'
$repo=(Resolve-Path -LiteralPath $RepositoryRoot).Path
$meta=Get-Content -LiteralPath $MetadataFile -Raw | ConvertFrom-Json -AsHashtable
if(!$meta.resolve.root){throw 'Cargo metadata has no root package; run in the standalone prototype workspace'}
if((Test-Path -LiteralPath $OutputDirectory) -and @(Get-ChildItem -LiteralPath $OutputDirectory -Force).Count){throw 'License output must be a new or empty directory'}
$out=(New-Item -ItemType Directory -Force -Path $OutputDirectory).FullName
$issues=[System.Collections.Generic.List[string]]::new()
$records=[System.Collections.Generic.List[object]]::new()
$packages=@{}; foreach($p in $meta.packages){$packages[$p.id]=$p}
$nodes=@{}; foreach($n in $meta.resolve.nodes){$nodes[$n.id]=$n}
$rootId=[string]$meta.resolve.root
$todo=[System.Collections.Generic.Queue[string]]::new()
$seen=[System.Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
$todo.Enqueue($rootId)
# Cargo metadata must have been generated with --locked --filter-platform TARGET.
# Traverse resolved, active normal dependency edges; build/dev-only crates never
# get silently counted as runtime. Compare closure against cargo tree independently.
while($todo.Count){
    $id=$todo.Dequeue()
    if(!$seen.Add($id)){continue}
    if(!$nodes.ContainsKey($id) -or !$packages.ContainsKey($id)){throw "Metadata missing resolved package $id"}
    foreach($dep in $nodes[$id].deps){
        if(@($dep.dep_kinds | Where-Object {$null -eq $_.kind -or $_.kind -eq 'normal'}).Count){$todo.Enqueue([string]$dep.pkg)}
    }
}
$tree=@(& cargo tree --locked --target $Target -e normal,no-proc-macro --prefix none --format '{p}')
if($LASTEXITCODE){throw 'Locked runtime cargo tree failed'}
$treePairs=[System.Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
foreach($line in $tree){
    $value=([string]$line).Trim(); if(!$value){continue}
    if($value -notmatch '^([A-Za-z0-9_-]+) v([^\s]+)(?:\s+.*)?$'){throw "Unrecognized cargo tree package line: $value"}
    [void]$treePairs.Add("$($Matches[1])@$($Matches[2])")
}
# cargo metadata's resolver can contain a feature union from other build/dev
# contexts even with --filter-platform (observed in actual Stage 3 metadata).
# The locked target cargo tree -e normal is the active graph authority. Cross
# check its exact name/version against resolved metadata IDs and require an
# unambiguous ID, while recording (not licensing as active) union-only nodes.
$metadataClosureCount=$seen.Count
$byPair=@{}
foreach($id in $seen){
    $p=$packages[$id];$pair="$($p.name)@$($p.version)"
    if(!$byPair.ContainsKey($pair)){$byPair[$pair]=[System.Collections.Generic.List[string]]::new()}
    $byPair[$pair].Add($id)
}
$activeIds=[System.Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
foreach($pair in $treePairs){
    if(!$byPair.ContainsKey($pair)){$issues.Add("Active native cargo tree package absent from filtered metadata normal closure: $pair");continue}
    if($byPair[$pair].Count -ne 1){$issues.Add("Ambiguous exact package ID for active native cargo tree package: $pair");continue}
    [void]$activeIds.Add($byPair[$pair][0])
}
if(!$activeIds.Contains($rootId)){$issues.Add('Actual normal cargo tree omits prototype root package')}
$seen=$activeIds
# This is a conservative gate for known SPDX choices, NOT a substitute for legal
# review. Parse OR / AND / parentheses rather than assuming that any mention of
# MIT means an entire mixed-copyleft expression is license-compatible.
# Each chosen SPDX leaf must have an actual verified body in this package's
# collected texts. Deterministically prefer MIT, then other valid branches;
# AND retains every selected license. Inventing a missing body is forbidden.
$allowedAtoms=@('MIT','Apache-2.0','BSD-2-Clause','BSD-3-Clause','0BSD','ISC','Zlib','Unicode-3.0','Unicode-DFS-2016','Unlicense','CC0-1.0','BSL-1.0','LicenseRef-Slint-Royalty-free-2.0','Apache-2.0 WITH LLVM-exception')
$rank=@{'MIT'=1;'0BSD'=2;'ISC'=3;'BSD-2-Clause'=4;'BSD-3-Clause'=5;'Zlib'=6;'BSL-1.0'=7;'Apache-2.0'=8;'Unicode-3.0'=9;'Unicode-DFS-2016'=9;'Unlicense'=10;'CC0-1.0'=11;'LicenseRef-Slint-Royalty-free-2.0'=12;'Apache-2.0 WITH LLVM-exception'=13}
function Body-Kinds([string]$file,[string]$sha){
    $body=Get-Content -LiteralPath $file -Raw
    if(!$body){return}
    if($body -match '(?is)permission\s+is\s+hereby\s+granted,\s*free\s+of\s+charge,\s*to\s+any\s+person' -and $body -match '(?is)THE\s+SOFTWARE\s+IS\s+PROVIDED'){'MIT'}
    # Full Apache text, not merely a notice mentioning a license URL.
    if($body.Length -gt 6000 -and $body -match '(?is)Apache\s+License\s+Version\s+2\.0' -and $body -match '(?is)Terms\s+and\s+Conditions'){
        'Apache-2.0'
        if($body -match '(?is)LLVM\s+Exceptions?\s+to\s+the\s+Apache'){'Apache-2.0 WITH LLVM-exception'}
    }
    if($body -match '(?is)Redistribution\s+and\s+use\s+in\s+source\s+and\s+binary\s+forms' -and $body -notmatch '(?is)All\s+advertising\s+materials'){
        if($body -match '(?is)neither\s+the\s+name|names?\s+of\s+(?:its|the)\s+contributors\s+may\s+be\s+used'){'BSD-3-Clause'}else{'BSD-2-Clause'}
    }
    if($body -match '(?is)permission\s+to\s+use,\s*copy,\s*modify,\s*and/or\s+distribute'){
        if($body -match '(?is)provided\s+that\s+the\s+above\s+copyright\s+notice'){'ISC'}else{'0BSD'}
    }
    if($body -match '(?is)This\s+software\s+is\s+provided.{0,30}as.is.{0,100}without\s+any.{0,250}warranty' -and $body -match '(?is)origin\s+of\s+this\s+software\s+must\s+not\s+be\s+misrepresented'){'Zlib'}
    if($body -match '(?is)Unicode\s+License\s+V3' -and $body -match '(?is)permission\s+is\s+hereby\s+granted'){'Unicode-3.0'}
    if($body -match '(?is)Unicode,\s*Inc\.\s*License\s+Agreement.{0,100}Data\s+Files\s+and\s+Software' -and $body -match '(?is)permission\s+is\s+hereby\s+granted'){'Unicode-DFS-2016'}
    if($body -match '(?is)This\s+is\s+free\s+and\s+unencumbered\s+software\s+released\s+into\s+the\s+public\s+domain'){'Unlicense'}
    if($body -match '(?is)CC0\s+1\.0\s+Universal' -and $body.Length -gt 3000){'CC0-1.0'}
    if($body -match '(?is)Boost\s+Software\s+License\s*[-–]?\s*Version\s+1\.0' -and $body -match '(?is)Permission\s+is\s+hereby\s+granted'){'BSL-1.0'}
    # The license from Slint's actual pinned crate matches its official legal
    # page's SHA-256, independently confirmed before packaging.
    if($sha -ceq '5167f5056e850419106ab6265efbdca7cba4d99c849d1445ca0bbf6a1e2315fe'){'LicenseRef-Slint-Royalty-free-2.0'}
}
function Choice([bool]$valid,$atoms,[int]$score){
    return @{Valid=$valid;Atoms=@($atoms);Score=$score}
}
function Parse-Primary($state,[string]$pkgName,$available){
    if($state.Index -ge $state.Tokens.Count){throw 'Incomplete SPDX expression'}
    $t=$state.Tokens[$state.Index];$state.Index++
    if($t -ceq '('){
        $v=Parse-Or $state $pkgName $available
        if($state.Index -ge $state.Tokens.Count -or $state.Tokens[$state.Index] -cne ')'){throw 'Unclosed SPDX parentheses'}
        $state.Index++; return $v
    }
    if($t -cin @('AND','OR','WITH',')')){throw "Invalid SPDX atom $t"}
    if($state.Index -lt $state.Tokens.Count -and $state.Tokens[$state.Index] -ceq 'WITH'){
        $state.Index++
        if($state.Index -ge $state.Tokens.Count){throw 'Missing SPDX exception'}
        $t="$t WITH $($state.Tokens[$state.Index])";$state.Index++
    }
    $ok=($allowedAtoms -ccontains $t) -and $available.ContainsKey($t)
    if($t -ceq 'LicenseRef-Slint-Royalty-free-2.0'){$ok=$ok -and $pkgName -match '^(slint($|-)|i-slint-)'}
    if($ok){return (Choice $true @($t) ([int]$rank[$t]))}
    return (Choice $false @() 9999)
}
function Parse-And($state,[string]$pkgName,$available){
    $val=Parse-Primary $state $pkgName $available
    while($state.Index -lt $state.Tokens.Count -and $state.Tokens[$state.Index] -ceq 'AND'){
        $state.Index++; $right=Parse-Primary $state $pkgName $available
        if($val.Valid -and $right.Valid){$val=Choice $true @((@($val.Atoms)+@($right.Atoms))|Sort-Object -Unique) ($val.Score+$right.Score)}
        else{$val=Choice $false @() 9999}
    }
    return $val
}
function Parse-Or($state,[string]$pkgName,$available){
    $val=Parse-And $state $pkgName $available
    while($state.Index -lt $state.Tokens.Count -and $state.Tokens[$state.Index] -ceq 'OR'){
        $state.Index++; $right=Parse-And $state $pkgName $available
        if($right.Valid -and (!$val.Valid -or $right.Score -lt $val.Score)){$val=$right}
    }
    return $val
}
function Select-DeclaredChoice([string]$expression,[string]$pkgName,$available){
    if(!$expression){return (Choice $false @() 9999)}
    if($expression -ceq 'MIT/Apache-2.0'){$expression='MIT OR Apache-2.0'}
    elseif($expression -ceq 'Apache-2.0/MIT'){$expression='Apache-2.0 OR MIT'}
    $tokens=@([regex]::Matches($expression,'[A-Za-z0-9.+-]+|[()]') | ForEach-Object {$_.Value})
    if(($tokens -join '') -cne ($expression -replace '\s','')){return (Choice $false @() 9999)}
    $state=@{Tokens=$tokens;Index=0}
    try{
        $v=Parse-Or $state $pkgName $available
        if($state.Index -ne $tokens.Count){return (Choice $false @() 9999)}
        return $v
    }catch{return (Choice $false @() 9999)}
}
# Some crates omit workspace-root licenses from their packaged tarball. The
# verified-source supplement contains ONLY original upstream text, pinned to
# exact Git VCS commit from the checksum-verified crate archive. Re-check the
# frozen lock checksum, crate VCS provenance, original Git blob and SHA-256.
$supplements=@{}
$lockRaw=Get-Content Cargo.lock -Raw
$lockRecords=@{}
foreach($block in ($lockRaw -split '\[\[package\]\]')){
    $n=[regex]::Match($block,'(?m)^name = "([^"]+)"')
    $v=[regex]::Match($block,'(?m)^version = "([^"]+)"')
    $source=[regex]::Match($block,'(?m)^source = "([^"]+)"')
    $checksum=[regex]::Match($block,'(?m)^checksum = "([0-9a-f]{64})"')
    if($n.Success -and $v.Success -and $source.Success -and $checksum.Success){
        $lockRecords["$($n.Groups[1].Value)@$($v.Groups[1].Value)|$($source.Groups[1].Value)"]=$checksum.Groups[1].Value
    }
}
$supplementManifest=Join-Path $VerifiedSourcesDirectory 'manifest.json'
if(Test-Path -LiteralPath $supplementManifest){
    $supp=(Get-Content -LiteralPath $supplementManifest -Raw|ConvertFrom-Json -AsHashtable)
    foreach($item in $supp.entries){
        $key="$($item.name)@$($item.version)|$($item.source)"
        if($supplements.ContainsKey($key)){throw "Duplicate supplementary license package: $key"}
        $supplements[$key]=$item
    }
}
function Verified-Supplement($pkg,[string]$pkgBase){
    $key="$($pkg.name)@$($pkg.version)|$($pkg.source)"
    if(!$supplements.ContainsKey($key)){return $null}
    $v=$supplements[$key]
    if(!$lockRecords.ContainsKey($key) -or $lockRecords[$key] -cne $v.crate_checksum){throw "Supplement lock identity differs: $key"}
    $vcsFile=Join-Path $pkgBase '.cargo_vcs_info.json'
    if(!(Test-Path -LiteralPath $vcsFile -PathType Leaf)){throw "Verified supplement crate lacks VCS provenance: $key"}
    $vcs=Get-Content -LiteralPath $vcsFile -Raw|ConvertFrom-Json -AsHashtable
    if($vcs.git.sha1 -cne $v.git_commit -or [string]$vcs.path_in_vcs -cne [string]$v.path_in_vcs -or $pkg.repository -cne $v.repository){throw "Verified supplement VCS/repository differs: $key"}
    $expectedUrl="https://raw.githubusercontent.com/$($v.repository.Replace('https://github.com/',''))/$($v.git_commit)/$($v.source_path)"
    if($v.source_url -cne $expectedUrl -or $v.file -cne [IO.Path]::GetFileName($v.file)){throw "Invalid supplement source locator: $key"}
    $sfile=Join-Path $VerifiedSourcesDirectory $v.file
    $bytes=[IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $sfile).Path)
    $sha=(Get-FileHash -LiteralPath $sfile -Algorithm SHA256).Hash.ToLowerInvariant()
    if($sha -cne $v.sha256 -or $bytes.Length -ne $v.bytes){throw "Supplement license bytes differ: $key"}
    $prefix=[Text.Encoding]::ASCII.GetBytes("blob $($bytes.Length)"+[char]0)
    $blob=[Convert]::ToHexString([Security.Cryptography.SHA1]::HashData([byte[]]($prefix+$bytes))).ToLowerInvariant()
    if($blob -cne $v.git_blob){throw "Supplement license Git blob differs: $key"}
    return @{File=$sfile;Evidence=$v}
}
# Include unabridged ChasePaw root copyright notices, asset/license texts and
# prototype attribution. Preserve relative paths and exact original bytes.
$projectDir=Join-Path $out 'ChasePaw'
New-Item -ItemType Directory -Force $projectDir | Out-Null
foreach($n in @('LICENSE','NOTICE.md','licenses')){
    $p=Join-Path $repo $n
    if(!(Test-Path -LiteralPath $p)){$issues.Add("Missing original ChasePaw notice: $n");continue}
    Copy-Item -LiteralPath $p -Destination $projectDir -Recurse
}
$prototypeNotice=Join-Path (Get-Location).Path 'NOTICE'
if(Test-Path -LiteralPath $prototypeNotice){Copy-Item -LiteralPath $prototypeNotice -Destination (Join-Path $projectDir 'Prototype-NOTICE.txt')}else{$issues.Add('Missing independent settings prototype NOTICE')}
$projects=@(Get-ChildItem -LiteralPath $projectDir -Recurse -File | Sort-Object FullName | ForEach-Object {
    [ordered]@{path=[IO.Path]::GetRelativePath($out,$_.FullName).Replace('\','/');bytes=$_.Length;sha256=(Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()}
})
$crateOut=Join-Path $out 'runtime-crates'
New-Item -ItemType Directory -Force $crateOut | Out-Null
foreach($id in @($seen|Sort-Object)){
    $p=$packages[$id]
    if($id -ceq $rootId){continue} # own source license preserved above
    $name=[string]$p.name;$ver=[string]$p.version
    $dir=Join-Path $crateOut "$name-$ver"
    if(Test-Path -LiteralPath $dir){$issues.Add("Ambiguous license output for exact package ID $id");continue}
    New-Item -ItemType Directory $dir | Out-Null
    $base=(Get-Item -LiteralPath (Split-Path -Parent $p.manifest_path)).FullName
    $files=@{}
    $noticePattern='^(LICENSE|LICENCE|COPYING|NOTICE|UNLICENSE|COPYRIGHT)'
    foreach($f in Get-ChildItem -LiteralPath $base -File | Where-Object{$_.Name -match $noticePattern}){$files[$f.FullName]=$f}
    foreach($n in @('LICENSES','licenses')){
        $d=Join-Path $base $n
        if(Test-Path -LiteralPath $d -PathType Container){
            foreach($f in Get-ChildItem -LiteralPath $d -Recurse -File){$files[$f.FullName]=$f}
        }
    }
    if($p.license_file){
        $declared=Join-Path $base $p.license_file
        if(Test-Path -LiteralPath $declared -PathType Leaf){
            $f=Get-Item -LiteralPath $declared;$files[$f.FullName]=$f
        }else{$issues.Add("Declared license_file absent: $id / $($p.license_file)")}
    }
    # Some crates keep their license file under doc/ rather than the package root.
    # If no standard license text found, inspect named files recursively, retaining
    # their original relative paths; never synthesize a body from SPDX metadata.
    if(!$files.Count){
        foreach($f in Get-ChildItem -LiteralPath $base -Recurse -File | Where-Object{$_.Name -match $noticePattern}){$files[$f.FullName]=$f}
    }
    $copied=[System.Collections.Generic.List[object]]::new()
    $available=@{}
    foreach($f in @($files.Values|Sort-Object FullName)){
        $rel=[IO.Path]::GetRelativePath($base,$f.FullName)
        if($rel -eq '..' -or $rel.StartsWith('..\') -or [IO.Path]::IsPathRooted($rel)){$issues.Add("License file outside package directory: $id");continue}
        if(!$f.Length){$issues.Add("Empty license text: $id / $rel");continue}
        $dest=Join-Path $dir $rel
        New-Item -ItemType Directory -Force (Split-Path -Parent $dest)|Out-Null
        Copy-Item -LiteralPath $f.FullName -Destination $dest
        $sourceHash=(Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        $destHash=(Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash.ToLowerInvariant()
        if($sourceHash -cne $destHash){throw "License copy hash mismatch: $id / $rel"}
        $rec=[ordered]@{path=$rel.Replace('\','/');bytes=$f.Length;sha256=$sourceHash;origin='crate archive'}
        $copied.Add($rec)
        foreach($kind in @(Body-Kinds $dest $sourceHash)){if(!$available.ContainsKey($kind)){$available[$kind]=$rec}}
    }
    # Only exact, explicitly recorded upstream source text can fill an omitted
    # crate-root license. A successful SPDX body selection is still mandatory.
    $expression=[string]$p.license
    $choice=Select-DeclaredChoice $expression $name $available
    if(!$choice.Valid){
        try{
            $verified=Verified-Supplement $p $base
            if($verified){
                $v=$verified.Evidence;$rel='UPSTREAM-'+$v.file;$dest=Join-Path $dir $rel
                Copy-Item -LiteralPath $verified.File -Destination $dest
                $rec=[ordered]@{path=$rel;bytes=$v.bytes;sha256=$v.sha256;origin='exact upstream VCS';source_url=$v.source_url;git_commit=$v.git_commit;git_blob=$v.git_blob;crate_checksum=$v.crate_checksum}
                $copied.Add($rec)
                foreach($kind in @(Body-Kinds $dest $v.sha256)){if(!$available.ContainsKey($kind)){$available[$kind]=$rec}}
                $choice=Select-DeclaredChoice $expression $name $available
            }
        }catch{$issues.Add("Supplement verification failed for $id : $_")}
    }
    if(!$copied.Count){$issues.Add("No original license/notice text found: $id")}
    if(!$choice.Valid){$issues.Add("No complete verifiable license branch selected: $id / $expression / known bodies: $((@($available.Keys)|Sort-Object) -join ',')")}
    $selections=@(foreach($kind in $choice.Atoms){$x=$available[$kind];[ordered]@{license=$kind;path=$x.path;sha256=$x.sha256;origin=$x.origin}})
    # Metadata is evidence only, never treated as an actual license body.
    Set-Content -LiteralPath (Join-Path $dir 'declared-license.txt') -Encoding utf8NoBOM -Value $expression
    $procMacro=@($p.targets|Where-Object{ $_.kind -contains 'proc-macro' }).Count -gt 0
    $records.Add([ordered]@{package_id=$id;name=$name;version=$ver;source=[string]$p.source;declared_license=$expression;allowed_choice=$choice.Valid;selected_licenses=$selections;proc_macro_compile_only=$procMacro;license_files=$copied.ToArray();body_count=$copied.Count})
}
$summary=[ordered]@{target=$Target;root_package_id=$rootId;actual_runtime_tree_package_count=$treePairs.Count;resolved_metadata_normal_closure_count=$metadataClosureCount;active_runtime_package_count=$seen.Count;metadata_union_only_count=$metadataClosureCount-$seen.Count;active_runtime_dependency_count=$seen.Count-1;package_records=$records.Count;project_notices=$projects;dependencies=$records.ToArray();issues=$issues.ToArray();complete=($issues.Count -eq 0 -and $records.Count -eq $seen.Count-1);notes='Locked target cargo tree -e normal,no-proc-macro active runtime package pairs mapped to unique resolved metadata IDs. Metadata-only feature-union nodes, compile-only proc-macro chains and own crate excluded from third-party runtime gate. Each selected SPDX OR/AND leaf has a verified original source license body. Each recorded license file is actual crate/source bytes; allowed_choice is a conservative SPDX gate, not legal advice.'}
$summary | ConvertTo-Json -Depth 16 | Set-Content -LiteralPath (Join-Path $out 'runtime-license-manifest.json') -Encoding utf8NoBOM
if(!$summary.complete){$issues|ForEach-Object{Write-Host "LICENSE_GATE_REVIEW: $_"};throw "License collection/review incomplete ($($issues.Count) issues); retain manifest and do not distribute this candidate"}
Write-Host "LICENSE_GATE_PASS exact active-runtime IDs=$($seen.Count-1), original license body records=$($records.Count), ChasePaw notices=$($projects.Count)"

