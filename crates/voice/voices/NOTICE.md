# Where the voices come from

## Ada and Byron

Neither of them is a person. `ada.voice` and `byron.voice` hold measurements
of two synthetic speakers in
[Kokoro-82M](https://huggingface.co/hexgrad/Kokoro-82M) by hexgrad, which is
licensed under [Apache 2.0](https://www.apache.org/licenses/LICENSE-2.0).
Ada comes from the speaker called Heart and Byron from Michael. The names are
ours, and hexgrad hasn't taken part in this project or endorsed it.

We had each of them read 1,132 sentences. We analysed the readings into
spectra, turbulence, pitch and contact, kept the sounds that new sentences call
for, grew decision trees on them and packed the result. For rhythm and melody
the trees also learned from how the speakers would time 19,500 and 24,000
sentences that [Tatoeba](https://tatoeba.org) contributors have placed in the
public domain ([CC0](https://creativecommons.org/publicdomain/zero/1.0/)). The
files contain no waveform and no neural network.

The 1,132 sentences and the sounds in them come from the
[CMU ARCTIC databases](http://www.festvox.org/cmu_arctic/) by John Kominek
and Alan W Black. Two of its speakers, SLT and BDL, also taught our tools where
one sound ends and the next begins, and were the first Ada and Byron. The
original licence follows.

```text

This voice is free for use for any purpose (commercial or otherwise)
subject to the pretty light restrictions detailed below.

############################################################################
###                                                                       ##
###                     Carnegie Mellon University                        ##
###                         Copyright (c) 2003                            ##
###                        All Rights Reserved.                           ##
###                                                                       ##
###  Permission to use, copy, modify,  and licence this software and its  ##
###  documentation for any purpose, is hereby granted without fee,        ##
###  subject to the following conditions:                                 ##
###   1. The code must retain the above copyright notice, this list of    ##
###      conditions and the following disclaimer.                         ##
###   2. Any modifications must be clearly marked as such.                ##
###   3. Original authors' names are not deleted.                         ##
###                                                                       ##
###  THE AUTHORS OF THIS WORK DISCLAIM ALL WARRANTIES WITH REGARD TO      ##
###  THIS SOFTWARE, INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY   ##
###  AND FITNESS, IN NO EVENT SHALL THE AUTHORS BE LIABLE FOR ANY         ##
###  SPECIAL, INDIRECT OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES            ##
###  WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN   ##
###  AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,          ##
###  ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF       ##
###  THIS SOFTWARE.                                                       ##
###                                                                       ##
############################################################################
###                                                                       ##
###  See http://www.festvox.org/cmu_arctic/ for more details              ##
###                                                                       ##
############################################################################
```

## Pronunciation

`english.words` is a compact form of the
[CMU Pronouncing Dictionary](https://github.com/cmusphinx/cmudict). It is
modified: it keeps the first pronunciation of each word, marks reduced
vowels and adds a few syllables that singers use.

```text
Copyright (C) 1993-2015 Carnegie Mellon University. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
   The contents of this file are deemed to be source code.

2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in
   the documentation and/or other materials provided with the
   distribution.

This work was supported in part by funding from the Defense Advanced
Research Projects Agency, the Office of Naval Research and the National
Science Foundation of the United States of America, and by member
companies of the Carnegie Mellon Sphinx Speech Consortium. We acknowledge
the contributions of many volunteers to the expansion and improvement of
this dictionary.

THIS SOFTWARE IS PROVIDED BY CARNEGIE MELLON UNIVERSITY ``AS IS'' AND
ANY EXPRESSED OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL CARNEGIE MELLON UNIVERSITY
NOR ITS EMPLOYEES BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

## Singing

How a sung note differs from a spoken vowel comes from our own measurements
of recordings in [VocalSet](https://zenodo.org/records/1193957) by Julia
Wilkins, Prem Seetharaman, Alison Wahl and Bryan Pardo, which is licensed
under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The code
holds medians over 10 to 20 singers: the breath noise of a held vowel, small
drifts of pitch, vibrato, the timing of a step between notes, the opening of
the mouth and how the spectrum opens in a louder note. No recording or
singer from it is included.

The strength of a note over its length and of the notes in a phrase comes
from our measurements of 40 excerpts in
[Vocadito](https://zenodo.org/records/5578807) by Rachel Bittner and others,
which is licensed under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The code holds a
few medians. No recording or singer from it is included.

## Melody of speech

How high an accent goes, what an exclamation mark does, how a question
climbs, how a short answer falls and how long a word on its own lasts come
from our measurements of 950 sentences in [LibriTTS](https://www.openslr.org/60/) by Heiga Zen and others, which is
licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). It
is made from [LibriVox](https://librivox.org) audiobooks. The code holds a
few medians. No recording or reader from it is included.

## Feelings

How anger, joy, fear, sadness and disgust change a voice comes from our
measurements of 2,277 clips by 28 actors in
[CREMA-D](https://github.com/CheyneyComputerScience/CREMA-D) by Houwei Cao and
others. The database is made available under the
[Open Database License](http://opendatacommons.org/licenses/odbl/1.0/), and
its contents under the
[Database Contents License](http://opendatacommons.org/licenses/dbcl/1.0/).
The code holds five medians for each feeling. No recording or actor from it
is included.
