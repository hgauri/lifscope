# Security

LifScope opens files that others made, without a connection to the network. A file that crashes it, makes it write outside the place you chose, or runs anything is a security problem.

**To report one**, use *Report a vulnerability* in the Security tab of this repository. If it is not offered there, open an issue that says only that you have a security problem to report, without details. Please do not attach unpublished data; a small file made for the purpose is best.

Only the newest version is corrected. This is a project of one person, so there is no promised time for an answer.

**Downloads.** The only official ones are on the Releases page of this repository, each with a SHA-256. They are not signed.

**Known limits.** Files are mapped into memory. If a network drive or USB stick disconnects while a file on it is open, the system ends the program; copy recordings to a local disk first. For MP4 movies LifScope starts the ffmpeg whose path the export window shows.
