/* Release metadata is public. Keep the GitHub release page as the no-JS
   fallback and never send visitors to a guessed binary URL. */
(() => {
  const repo = 'hgauri/lifscope'
  const base = 'https://github.com/' + repo + '/releases'
  const el = (tag, text) => {
    const node = document.createElement(tag)
    if (text) node.textContent = text
    return node
  }
  function link(url, text) {
    const a = el('a', text)
    a.href = url
    a.className = 'link'
    return a
  }
  function show(release) {
    const {tag_name: tag, assets, published_at, draft, prerelease} = release
    if (draft || prerelease || typeof tag !== 'string' || !tag ||
        !Array.isArray(assets) || !published_at || !Number.isFinite(Date.parse(published_at))) return
    const encoded = encodeURIComponent(tag)
    const page = base + '/tag/' + encoded
    const prefix = base + '/download/' + encoded + '/'
    const files = assets.filter(a => a.state === 'uploaded' &&
      a.browser_download_url === prefix + encodeURIComponent(a.name) && a.size > 0)
    const section = document.querySelector('#releases')
    const previous = section.querySelector('details')
    const same = previous.querySelector('.version').firstChild.textContent.trim() === tag
    const entry = el('details')
    entry.open = previous.open
    const summary = el('summary')
    const version = el('div', tag)
    version.className = 'version'
    const date = el('time', new Date(published_at).toLocaleDateString('en-US',
      {timeZone:'UTC', month:'short', day:'numeric', year:'numeric'}))
    date.dateTime = published_at
    version.append(el('span','Latest'),date)
    const title = same ? previous.querySelector('strong').textContent : release.name || 'LifScope ' + tag
    summary.append(version,el('strong',title))
    const notes = el('div')
    notes.className = 'notes published'
    const body = (release.body || '').trim()
    const excerpt = body.split(/^##\s+(?:what.s new|what is new|changes|highlights)\s*$/im).pop()
      .split(/^##\s/m)[0].trim().replace(/^[#>* -]+/gm,'').replace(/[*_`]/g,'')
      .replace(/\[([^\]]+)\]\([^)]+\)/g,'$1').slice(0,420)
    const copy = same ? previous.querySelector('.notes').textContent :
      excerpt + (excerpt.length === 420 ? '…' : '')
    if (copy) notes.append(el('p',copy))
    notes.append(link(page,'Full release notes on GitHub ↗'))
    const platforms = [['Windows x64',/windows-x64\.zip$/i],['Mac (Apple silicon)',/macos-arm64\.zip$/i]]
    const targets = platforms.map(([label, pattern]) => {
      const matches = files.filter(a => pattern.test(a.name))
      if (matches.length !== 1) {
        notes.append(el('p',label + ' — see GitHub for available files.'))
        return page
      }
      const file = matches[0]
      const row = el('div')
      row.className = 'binary'
      row.append(link(file.browser_download_url,label + ' · ' + (file.size/1000000).toFixed(2) + ' MB'))
      const checksum = files.find(a => a.name === file.name + '.sha256')
      if (checksum) row.append(link(checksum.browser_download_url,'SHA-256 file'))
      if (/^sha256:[a-f0-9]{64}$/i.test(file.digest)) row.append(el('code','SHA-256  ' + file.digest.slice(7)))
      notes.append(row)
      return file.browser_download_url
    })
    entry.append(summary,notes)
    if (same) previous.replaceWith(entry)
    else {
      previous.open = false
      previous.before(entry)
    }
    const meta = document.querySelector('.meta a')
    meta.textContent = 'Version ' + tag.replace(/^v(?=\d)/,'')
    meta.href = '#releases'
    document.querySelector('#guide .steps a').href = page
    document.querySelectorAll('.downloads a').forEach((button,i) => button.href = targets[i])
  }
  fetch('https://api.github.com/repos/' + repo + '/releases/latest', {
    credentials:'omit', cache:'no-cache'
  }).then(response => {
    if (!response.ok) throw Error('Release unavailable')
    return response.json()
  }).then(show).catch(() => {
    // The static links remain usable offline from the API or when rate limited.
  })
})()
