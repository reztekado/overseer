# SPDX-License-Identifier: AGPL-3.0-only
"""Makes speech.safetensors from the two original networks. See README.md in this directory.

python3 -m venv venv && venv/bin/pip install numpy onnx
venv/bin/python convert.py vosk-model-small-en-us-0.15/am/final.mdl silero_vad.onnx speech.safetensors
"""

import json
import re
import struct
import sys

import numpy as np
import onnx

MELS = 40
PHONES = 40


class Kaldi:
    """The parts of a Kaldi nnet3 model that this program needs."""

    def __init__(self, path):
        self.data = open(path, "rb").read()
        starts = [m.start() for m in re.finditer(b"<ComponentName> ", self.data)]
        self.components = {}
        for start, end in zip(starts, starts[1:] + [len(self.data)]):
            part = self.data[start:end]
            self.components[part[16:80].split(b" ")[0].decode()] = part

    @staticmethod
    def integer(data, position):
        return struct.unpack("<i", data[position + 1 : position + 5])[0]

    def number(self, component, key):
        part = self.components[component]
        position = part.index(key) + len(key)
        return struct.unpack("<f", part[position + 1 : position + 5])[0]

    def tensor(self, component, key):
        part = self.components[component]
        position = part.index(key) + len(key)
        kind = part[position : position + 3]
        position += 3
        shape = [self.integer(part, position)]
        if kind == b"FM ":
            position += 5
            shape.append(self.integer(part, position))
        elif kind != b"FV ":
            raise ValueError(f"{component} has the unknown type {kind}")
        return np.frombuffer(part, "<f4", int(np.prod(shape)), position + 5).reshape(shape)

    def linear(self, component):
        part = self.components[component]
        key = b"<LinearParams> " if b"<LinearParams> " in part else b"<Params> "
        return self.tensor(component, key)

    def bias(self, component):
        return self.tensor(component, b"<BiasParams> ")

    def normalization(self, component):
        """Offset and factor of a batch normalization."""
        variance = self.tensor(component, b"<StatsVar> ") + self.number(component, b"<Epsilon> ")
        factor = self.number(component, b"<TargetRms> ") / np.sqrt(variance)
        return self.tensor(component, b"<StatsMean> "), factor

    def offsets(self, component):
        part = self.components[component]
        position = part.index(b"<TimeOffsets> ") + 14
        return list(struct.unpack_from(f"<{self.integer(part, position)}i", part, position + 5))

    def phones(self):
        """Matrix that gives the probabilities of the phones from those of the network outputs."""
        position = self.data.index(b"<Tuples> ") + 9
        raw = np.frombuffer(self.data, np.uint8, 20 * self.integer(self.data, position), position + 5)
        tuples = raw.reshape(-1, 5)[:, 1:].copy().view("<i4").reshape(-1, 4)
        matrix = np.zeros((PHONES, tuples[:, 2:].max() + 1), "f4")
        for phone, _, *outputs in tuples:
            # The first 10 numbers are silence. Each other phone has 4 forms for its place in the word.
            matrix[0 if phone <= 10 else (phone - 11) // 4 + 1, outputs] = 1
        return matrix / matrix.sum(0).clip(1)


def cepstrum():
    """Matrix from the logarithms of the mel bands to the input of the network."""
    n = np.arange(MELS)
    matrix = np.sqrt(2 / MELS) * np.cos(np.pi / MELS * n[:, None] * (n + 0.5))
    matrix[0] = np.sqrt(1 / MELS)
    return matrix * (1 + 11 * np.sin(np.pi * n / 22))[:, None]


def phone_network(path):
    net = Kaldi(path)
    tensors, details = {}, {}

    def layer(name, weights, bias=None):
        tensors[f"{name}.weight"] = weights
        if bias is not None:
            tensors[f"{name}.bias"] = bias

    def activation(name, component):
        """The mean value moves into the threshold: max(x, 0) - mean."""
        tensors[f"{name}.mean"], tensors[f"{name}.factor"] = net.normalization(component)

    # The input is the cepstrum with its two differences. The data of the speaker are 0.
    mean, factor = net.normalization("delta")
    weights = net.linear("tdnn1.affine")[:, : 3 * MELS] * factor
    layer(
        "phones.input",
        weights @ np.kron(np.eye(3), cepstrum()),
        net.bias("tdnn1.affine") - weights @ mean,
    )
    activation("phones.input", "tdnn1.batchnorm")
    names = [name[:-7] for name in net.components if re.fullmatch(r"tdnnf\d+\.linear", name)]
    for number, name in enumerate(names):
        before, after = net.offsets(f"{name}.linear"), net.offsets(f"{name}.affine")
        steps = {-n for n in before if n} | {n for n in after if n}
        assert len(steps) <= 1 and before[-1] == 0 and after[0] == 0
        details[f"phones.{number}"] = f"{steps.pop() if steps else 0}"
        layer(f"phones.{number}.first", net.linear(f"{name}.linear"))
        layer(f"phones.{number}.second", net.linear(f"{name}.affine"), net.bias(f"{name}.affine"))
        activation(f"phones.{number}", f"{name}.batchnorm")
    weights = net.linear("prefinal-xent.affine") @ net.linear("prefinal-l")
    layer("phones.last", weights, net.bias("prefinal-xent.affine"))
    activation("phones.last", "prefinal-xent.batchnorm1")
    # The last normalization is a part of the output matrix.
    mean, factor = net.normalization("prefinal-xent.batchnorm2")
    output = net.linear("output-xent.affine") * factor
    layer("phones.reduce", net.linear("prefinal-xent.linear"))
    layer("phones.output", output, net.bias("output-xent.affine") - output @ mean)
    layer("phones.groups", net.phones())
    return tensors, details


def speech_detector(path):
    graph = onnx.load(path).graph
    branch = next(a.g for n in graph.node if n.op_type == "If" for a in n.attribute if a.name == "then_branch")
    source = {t.name.removeprefix("16k/"): onnx.numpy_helper.to_array(t) for t in branch.initializer}
    tensors = {}
    for n in range(4):
        # A convolution of three frames is one matrix for the three frames in sequence.
        weights = source[f"encoder.{n}.reparam_conv.weight"]
        tensors[f"detector.{n}.weight"] = weights.transpose(0, 2, 1).reshape(len(weights), -1)
        tensors[f"detector.{n}.bias"] = source[f"encoder.{n}.reparam_conv.bias"]
    tensors["detector.memory.weight"] = np.concatenate(
        [source["decoder.rnn.weight_ih"], source["decoder.rnn.weight_hh"]], 1
    )
    tensors["detector.memory.bias"] = source["decoder.rnn.bias_ih"] + source["decoder.rnn.bias_hh"]
    tensors["detector.output.weight"] = source["decoder.decoder.2.weight"].reshape(1, -1)
    tensors["detector.output.bias"] = source["decoder.decoder.2.bias"]
    return tensors


def save(path, tensors, details):
    header, data = {"__metadata__": details}, b""
    for name, tensor in tensors.items():
        part = np.asarray(tensor).astype("<f2")
        assert np.isfinite(part).all(), name
        header[name] = {"dtype": "F16", "shape": list(part.shape), "data_offsets": [len(data), len(data) + part.nbytes]}
        data += part.tobytes()
    text = json.dumps(header, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 8)
    with open(path, "wb") as file:
        file.write(struct.pack("<Q", len(text)) + text + data)


def main():
    phones, silero, output = sys.argv[1:]
    tensors, details = phone_network(phones)
    save(output, tensors | speech_detector(silero), details)


if __name__ == "__main__":
    main()
