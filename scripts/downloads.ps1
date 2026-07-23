# Prints download counts for every release asset of Rustic Whiteboard.
# Usage: .\scripts\downloads.ps1
$releases = Invoke-RestMethod "https://api.github.com/repos/Kagwep/rusticboard/releases"
$total = 0
foreach ($rel in $releases) {
    Write-Host "`n$($rel.tag_name)  ($($rel.published_at))" -ForegroundColor Yellow
    foreach ($a in $rel.assets) {
        Write-Host ("  {0,-55} {1,6} downloads" -f $a.name, $a.download_count)
        $total += $a.download_count
    }
}
Write-Host "`nTOTAL: $total downloads" -ForegroundColor Green
